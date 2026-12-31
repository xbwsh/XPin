using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;

namespace XPin
{
    // Preview is opt-in. Recordings retain every native frame; the UI only needs
    // a compact downsampled image. FFmpeg never opens a generic default camera.
    sealed class ThermalStream
    {
        readonly CancellationToken shutdown;
        CancellationTokenSource cancel;
        Task task;

        public ThermalStream(CancellationToken shutdown) { this.shutdown = shutdown; }

        public void Start(Request r)
        {
            Stop();
            cancel = CancellationTokenSource.CreateLinkedTokenSource(shutdown);
            var token = cancel.Token;
            task = Task.Factory.StartNew(() => Capture(r, token), CancellationToken.None,
                TaskCreationOptions.LongRunning, TaskScheduler.Default);
        }

        void Capture(Request r, CancellationToken token)
        {
            var elapsed = new Stopwatch();
            var preview = new Stopwatch();
            ThermalWriter archive = null;
            try
            {
                try
                {
                    ThermalCamera.Run(token, frame => {
                        if (!elapsed.IsRunning)
                        {
                            string folder = "";
                            if (r.save)
                            {
                                folder = Path.Combine(Program.Home, "thermal-" + Guid.NewGuid().ToString("N"));
                                archive = new ThermalWriter(folder, new ThermalLayout {
                                    startedAt = frame.Received / 1000.0 - 978307200, zones = new ThermalZone[0]
                                });
                            }
                            elapsed.Start();
                            Program.Send(r, "thermal_started", new { folder });
                        }
                        if (archive != null)
                            archive.Append(frame, archive.Count == 0 ? 0 : (long)(elapsed.Elapsed.TotalSeconds * 1e6), 1);
                        if (preview.IsRunning && preview.ElapsedMilliseconds < 200) return;
                        preview.Restart();
                        var pixels = new int[48 * 64];
                        for (int y = 0; y < 64; y++)
                            for (int x = 0; x < 48; x++)
                                pixels[y * 48 + x] = frame.Raw((4 * y + 2) * 192 + 4 * x + 2);
                        Program.Send(r, "thermal_frame", new { pixels, stats = frame.Full, center = frame.At(96, 128) });
                    });
                }
                catch (Exception) { if (!token.IsCancellationRequested) throw; }
                finally
                {
                    if (archive != null) using (archive) archive.Finish(elapsed.Elapsed.TotalSeconds);
                }
            }
            catch (Exception e) { Program.Send(r, "thermal_failed", null, e.GetBaseException().Message); }
        }

        public void Stop()
        {
            if (task == null) return;
            cancel.Cancel();
            task.GetAwaiter().GetResult();
            cancel.Dispose();
            task = null;
        }
    }
}
