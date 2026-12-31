// A capture owns one transport lease and one journal for its entire lifetime.
// Each resume creates a fresh sampler so frame/CPU baselines never span a pause.
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

namespace XPin
{
    internal sealed class Session : IDisposable
    {
        internal readonly Request Start;
        internal readonly Device Phone;
        internal readonly string PathName;
        internal volatile bool Failed;
        readonly DateTime started = DateTime.UtcNow;
        readonly Stopwatch elapsed = new Stopwatch();
        readonly IDisposable lease;
        readonly JavaScriptSerializer journalJson = new JavaScriptSerializer();
        StreamWriter writer;
        CancellationTokenSource cancel;
        Task task;
        int segment;
        double lastSeconds;
        bool closed;

        internal Session(Request request, Device phone)
        {
            Start = request;
            Phone = phone;
            lease = Tools.HoldTransport(phone, false);
            PathName = Path.Combine(Program.Home, started.ToString("yyyyMMdd-HHmmss-") +
                                    Guid.NewGuid().ToString("N") + ".jsonl");
        }

        void Append(Sample point)
        {
            if (writer == null)
            {
                Directory.CreateDirectory(Program.Home);
                writer = new StreamWriter(new FileStream(PathName, FileMode.CreateNew, FileAccess.Write,
                    FileShare.Read), new UTF8Encoding(false)) { AutoFlush = true };
                writer.WriteLine(journalJson.Serialize(new {
                    Product = Start.mode == "perf" ? "PerfTest" : "ChargeTest",
                    Name = Phone.Name, Platform = Phone.Platform, Wireless = Phone.Wireless,
                    Target = Start.mode == "perf" ? Start.target : "", Started = started,
                    Schema = 1, Source = "XPin"
                }));
            }
            writer.WriteLine(journalJson.Serialize(point));
            Program.Send(Start, "sample", point);
        }

        ISampler Open()
        {
            if (Start.mode == "charge") return new ChargeSampler(Phone, Start.meter);
            if (Phone.Platform == "iOS") return new IOSPerf(Phone, Start.target);
            return new PerfSampler(Phone, Start.target, Start.layer, Start.recorder);
        }

        internal void Resume(Request request, CancellationToken shutdown)
        {
            if (task != null || closed || Failed) throw new InvalidOperationException("无法开始或恢复此采集。");
            // Do setup on the command worker. If setup fails no started event
            // is sent; a paused session remains resumable or may be stopped.
            var sampler = Open();
            cancel = CancellationTokenSource.CreateLinkedTokenSource(shutdown);
            segment++;
            Program.Send(request, segment == 1 ? "started" : "resumed", new {
                file = PathName, run = Start.id, started = new DateTimeOffset(started).ToUnixTimeMilliseconds()
            });
            var token = cancel.Token;
            task = Task.Factory.StartNew(() => Collect(sampler, token), CancellationToken.None,
                TaskCreationOptions.LongRunning, TaskScheduler.Default);
        }

        void Collect(ISampler sampler, CancellationToken token)
        {
            var batch = sampler as IBatchSampler;
            var offset = Math.Max(0, lastSeconds - elapsed.Elapsed.TotalSeconds);
            var origin = elapsed.Elapsed.TotalSeconds + offset;
            elapsed.Start();
            // Device-side buffering can reconnect for up to two minutes. iOS
            // uses its own 40 s developer-service warm-up and 15 s idle timeout.
            var silence = Stopwatch.StartNew();
            int idleLimit = Phone.Platform == "iOS" ? 45 :
                (Start.recorder && Phone.Platform == "Android" && PerfSampler.RecorderAvailable ? 135 : 30);
            try
            {
                using (sampler)
                {
                    while (!token.IsCancellationRequested)
                    {
                        var tick = elapsed.Elapsed.TotalSeconds;
                        Sample[] points;
                        string note = null;
                        try
                        {
                            points = batch == null ? new[] { sampler.Read(token) } : batch.ReadBatch(token).ToArray();
                            if (points.Length == 0) note = batch.Status;
                        }
                        catch (OperationCanceledException) { throw; }
                        catch (ObjectDisposedException) { throw; }
                        catch (Exception e)
                        {
                            token.ThrowIfCancellationRequested();
                            note = e.GetBaseException().Message;
                            points = new[] { new Sample { Note = note } };
                        }
                        token.ThrowIfCancellationRequested();
                        double now = Stopwatch.GetTimestamp() / (double)Stopwatch.Frequency;
                        double end = elapsed.Elapsed.TotalSeconds + offset;
                        long wall = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                        foreach (var p in points)
                        {
                            if (p.HasData || (p.FrameMs != null && p.FrameMs.Length > 0)) silence.Restart();
                            else
                            {
                                note = p.Note ?? "当前没有有效读数";
                                if (writer == null || (batch != null && Phone.Platform == "iOS")) continue;
                            }
                            p.Seconds = p.DeviceSeconds.HasValue ? origin + p.DeviceSeconds.Value : end;
                            if (p.Seconds < lastSeconds || Double.IsNaN(p.Seconds) || Double.IsInfinity(p.Seconds))
                                throw new InvalidDataException("设备采样时间无效，请重启采集。");
                            if (p.MeterSeconds.HasValue) p.MeterSeconds += end - now;
                            if (p.BatterySeconds.HasValue) p.BatterySeconds += end - now;
                            p.UtcMs = wall + (long)Math.Round((p.Seconds - end) * 1000);
                            p.Segment = segment;
                            lastSeconds = p.Seconds;
                            Append(p);
                        }
                        if (silence.Elapsed.TotalSeconds > idleLimit)
                            throw new IOException("连续 " + idleLimit + " 秒未收到有效数据，采集已停止。" + note);
                        if (!String.IsNullOrWhiteSpace(note)) Program.Send(Start, "waiting", null, note);
                        int wait = (int)Math.Ceiling(1000 * (1 - (elapsed.Elapsed.TotalSeconds - tick)));
                        if (wait > 0 && token.WaitHandle.WaitOne(wait)) break;
                    }
                }
            }
            catch (Exception e)
            {
                if (!token.IsCancellationRequested)
                {
                    Failed = true;
                    try { Close(); }
                    catch (Exception closeError) { e = closeError; }
                    Program.Send(Start, "failed", new { run = Start.id }, e.GetBaseException().Message);
                }
            }
            finally { elapsed.Stop(); }
        }

        internal void Interrupt()
        {
            if (cancel != null) cancel.Cancel();
        }

        internal void Pause()
        {
            if (task == null) return;
            Interrupt();
            try { task.GetAwaiter().GetResult(); }
            finally { cancel.Dispose(); cancel = null; task = null; }
        }

        void Close()
        {
            if (closed) return;
            closed = true;
            try { if (writer != null) writer.Dispose(); }
            finally { if (lease != null) lease.Dispose(); }
        }

        public void Dispose()
        {
            try { Pause(); }
            finally { Close(); }
        }
    }
}
