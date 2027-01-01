using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace XPin
{
    // A process per capture isolates the userspace tunnel and its single-device stack.
    sealed class IOSPerf : IBatchSampler
    {
        [DataContract]
        sealed class Reply
        {
            [DataMember] public string Status { get; set; }
            [DataMember] public string Error { get; set; }
            [DataMember] public string Note { get; set; }
            [DataMember] public string[] Apps { get; set; }
            [DataMember] public bool Ready { get; set; }
            [DataMember] public bool? External { get; set; }
            [DataMember] public bool? Charging { get; set; }
            [DataMember] public double? Cpu { get; set; }
            [DataMember] public double? Fps { get; set; }
            [DataMember] public double? Power { get; set; }
            [DataMember] public double? Temperature { get; set; }
            [DataMember] public double? Battery { get; set; }
            [DataMember] public double? DeviceSeconds { get; set; }
            [DataMember] public double[] FrameMs { get; set; }
        }

        readonly Process process;
        readonly Stopwatch idle = Stopwatch.StartNew();
        Task<string> next;
        double last = -1;
        bool disposed;
        public string Status { get; private set; }

        public IOSPerf(Device device, string target) : this(device, target, "sample") { }

        IOSPerf(Device device, string target, string action)
        {
            if (action == "sample" && !Bundle(target)) throw new ArgumentException("请选择或填写有效的 iOS 应用标识。");
            var start = new ProcessStartInfo(Tools.AppleCollector(), Tools.AppleCommand(action, device, target)) {
                UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = AppDomain.CurrentDomain.BaseDirectory,
                RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8
            };
            Status = "正在连接 iOS 开发者服务…";
            process = Process.Start(start);
            try
            {
                process.ErrorDataReceived += delegate { }; // Drain service logs, never persist phone diagnostics.
                process.BeginErrorReadLine();
                next = process.StandardOutput.ReadLineAsync();
            }
            catch { Dispose(); throw; }
        }

        public static IOSPerf OpenBattery(Device device)
        {
            return new IOSPerf(device, null, "charge");
        }

        // One paired lockdown session per charging run. Request exactly one
        // fresh reading per tick. Never dequeue an older result after a timeout.
        public Battery ReadBattery(CancellationToken token, int timeout)
        {
            var tick = Stopwatch.StartNew();
            if (next != null)
            {
                if (!next.Wait(timeout, token))
                {
                    if (idle.Elapsed.TotalSeconds > 12) throw new TimeoutException("iOS 电池服务连接超时。");
                    return null;
                }
                if (!Decode(next.GetAwaiter().GetResult()).Ready) throw new IOException("iOS 电池服务不可用。");
                next = null;
            }
            int remaining = timeout - (int)tick.ElapsedMilliseconds;
            if (remaining < 1) return null;
            token.ThrowIfCancellationRequested();
            process.StandardInput.WriteLine("read");
            var reply = process.StandardOutput.ReadLineAsync();
            if (!reply.Wait(remaining, token)) throw new TimeoutException("iOS 电量读取超时，请检查连接。");
            var row = Decode(reply.GetAwaiter().GetResult());
            return new Battery {
                Level = row.Battery >= 0 && row.Battery <= 100 ? row.Battery : null,
                Charging = row.Charging, External = row.External
            };
        }

        static bool Bundle(string value)
        {
            return Regex.IsMatch(value ?? "", @"\A[A-Za-z0-9][A-Za-z0-9.-]{0,254}\z");
        }

        static Reply Decode(string line)
        {
            if (String.IsNullOrWhiteSpace(line) || line.Length > 1024 * 1024)
                throw new IOException("iOS 采集进程没有返回有效数据，请检查 xpin-ios.exe 是否完整。");
            using (var buffer = new MemoryStream(Encoding.UTF8.GetBytes(line)))
            {
                var reply = (Reply)new DataContractJsonSerializer(typeof(Reply)).ReadObject(buffer);
                if (reply == null) throw new IOException("iOS 采集数据为空。");
                if (!String.IsNullOrEmpty(reply.Error)) throw new IOException(reply.Error);
                return reply;
            }
        }

        public static List<string> Targets(Device device, bool list, CancellationToken token)
        {
            if (!list) return new List<string>();
            token.ThrowIfCancellationRequested();
            using (var client = new IOSPerf(device, null, "apps"))
            {
                if (!client.next.Wait(25000, token)) throw new TimeoutException("读取应用列表超时，请解锁 iPhone 后重试。");
                var apps = Decode(client.next.GetAwaiter().GetResult()).Apps;
                if (apps == null) throw new IOException("无法读取 iOS 应用列表。");
                return apps.Where(Bundle).Distinct().ToList();
            }
        }

        static Sample Parse(Reply row, double previous)
        {
            var time = row.DeviceSeconds;
            if (!time.HasValue || !Finite(time.Value) || time < 0 || time <= previous ||
                (row.FrameMs != null && row.FrameMs.Any(dt => !Finite(dt) || dt < 1)) ||
                (row.Fps.HasValue && (!(row.Fps > 0 && row.Fps <= 1000) || row.FrameMs == null || row.FrameMs.Length == 0)))
                throw new InvalidDataException("iOS 采集时间或呈现帧不完整。");
            return new Sample { DeviceSeconds = time, FrameMs = row.FrameMs, Fps = row.Fps, Cpu = row.Cpu,
                Battery = row.Battery, Temperature = row.Temperature, Power = row.Power,
                Note = row.Note ?? "iOS 应用呈现帧", Layer = "CoreProfile" };
        }

        static bool Finite(double number) { return !Double.IsNaN(number) && !Double.IsInfinity(number); }

        List<Sample> Poll(CancellationToken token, int max)
        {
            var batch = new List<Sample>();
            if (disposed) throw new ObjectDisposedException("iOS", Status);
            try
            {
                while (batch.Count < max && next.Wait(batch.Count == 0 ? 500 : 5, token))
                {
                    var row = Decode(next.GetAwaiter().GetResult());
                    next = process.StandardOutput.ReadLineAsync();
                    if (!String.IsNullOrEmpty(row.Status))
                    {
                        Status = row.Status;
                        idle.Restart();
                        break;
                    }
                    var point = Parse(row, last);
                    last = point.DeviceSeconds.Value;
                    batch.Add(point);
                    idle.Restart();
                    Status = "等待 iOS 设备返回下一组数据…";
                }
                if (idle.Elapsed.TotalSeconds > (last < 0 ? 40 : 32))
                    throw new TimeoutException("iOS 采集超时，请检查设备连接、开发者模式和映像。");
            }
            catch (OperationCanceledException) { throw; }
            catch (Exception error)
            {
                Status = error.GetBaseException().Message;
                Dispose();
                // Deliver any complete samples first. The next poll will end this segment.
                if (batch.Count == 0) throw new ObjectDisposedException("iOS", Status);
            }
            return batch;
        }

        public IEnumerable<Sample> ReadBatch(CancellationToken token) { return Poll(token, 64); }
        public Sample Read(CancellationToken token) { return Poll(token, 1).FirstOrDefault() ?? new Sample { Note = Status }; }

        public void Dispose()
        {
            if (disposed) return;
            disposed = true;
            try
            {
                process.StandardInput.Close();
                if (!process.WaitForExit(1500)) process.Kill();
            }
            catch (InvalidOperationException) { }
            catch (System.ComponentModel.Win32Exception) { }
            finally { process.Dispose(); }
        }

        public static void SelfTest()
        {
            var apps = Decode("{\"Apps\":[\"com.example.game\",\"--bad\"]}").Apps;
            if (apps.Count(Bundle) != 1 || Bundle("com.demo\n") || Bundle("game --help"))
                throw new Exception("iOS bundle validation failed");
            var data = Decode("{\"DeviceSeconds\":2.15,\"Fps\":50,\"FrameMs\":[20,20],\"Cpu\":23.5,\"Power\":0}");
            var point = Parse(data, 1);
            if (point.FrameMs.Length != 2 || point.Fps != 50 || point.Cpu != 23.5 || point.Power != 0 || point.Battery != null)
                throw new Exception("iOS data decoding failed");
            try { Parse(data, 2.15); }
            catch (InvalidDataException) { return; }
            throw new Exception("iOS duplicate timestamp accepted");
        }
    }
}
