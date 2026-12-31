using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Threading;

namespace XPin
{
    internal sealed class RecorderExpiredException : IOException { }

    // Device-side capture is opt-in. A session has one private directory and
    // one unpredictable local socket, with a separate ID inside each response.
    internal sealed partial class AndroidRecorder : IDisposable
    {
        private const string Resource = "XPinRecorder.zip";
        private readonly IRecorderTransport link;
        private readonly string package, layer;
        private readonly string session = Guid.NewGuid().ToString("D").ToUpperInvariant();
        private readonly Stopwatch timer = Stopwatch.StartNew();
        private readonly byte[] archive;
        private string DirectoryName { get { return "/data/local/tmp/xpin-perf-" + session; } }
        private string channel;
        private RecorderRing ring;
        private double lastReceipt;
        private int malformed, empty;
        private bool disconnected, created, disposed;
        public string Status { get; private set; }

        public static bool Available
        {
            get { return Assembly.GetExecutingAssembly().GetManifestResourceInfo(Resource) != null; }
        }

        private static byte[] EmbeddedArchive()
        {
            using (Stream stream = Assembly.GetExecutingAssembly().GetManifestResourceStream(Resource))
            {
                if (stream == null || stream.Length == 0 || stream.Length > 1048576)
                    throw new InvalidDataException("未内置 Android 缓存组件。");
                using (var buffer = new MemoryStream())
                {
                    stream.CopyTo(buffer);
                    return buffer.ToArray();
                }
            }
        }

        public AndroidRecorder(Device device, string package, string layer)
            : this(new RecorderTransport(device), package, layer, null) { }

        private AndroidRecorder(IRecorderTransport link, string package, string layer, byte[] archive)
        {
            this.link = link;
            this.package = package;
            this.layer = layer ?? "";
            this.archive = archive;
        }

        private string Request(string command, CancellationToken token)
        {
            return link.Request(channel, session + " " + command + "\n", token);
        }

        private void Start(CancellationToken token)
        {
            var bytes = archive ?? EmbeddedArchive();
            string path = DirectoryName;
            string made = link.Shell("umask 077; mkdir " + path + " && echo XPIN_CREATED", token, 4000);
            if (made.Trim() != "XPIN_CREATED") throw new IOException("无法创建设备缓存。");
            created = true;
            link.Upload(path + "/worker.zip", bytes, token);
            string launch = "cd " + path + " || exit 1; umask 077; chmod 400 worker.zip || exit 1; " +
                "(CLASSPATH=" + path + "/worker.zip nohup app_process /system/bin XPinRecorder " +
                session + " " + FrameFeed.Quote(package) + " " + FrameFeed.Quote(layer) + " bct </dev/null >/dev/null 2>&1 &); " +
                "for n in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do " +
                "[ -f ready ] && break; sleep 0.15; done; cat ready";
            double before = timer.Elapsed.TotalSeconds;
            string ready = link.Shell(launch, token, 6000);
            string[] parts = ready.Split((char[])null, StringSplitOptions.RemoveEmptyEntries);
            long origin;
            Guid id;
            if (parts.Length != 3 || parts[0] != session ||
                !Int64.TryParse(parts[1], NumberStyles.None, CultureInfo.InvariantCulture, out origin) || origin <= 0 ||
                !Guid.TryParseExact(parts[2], "D", out id) || id == Guid.Empty)
                throw new InvalidDataException("设备未启动缓存组件。");
            channel = id.ToString("D");
            if (Request("ping", token) != "OK\n") throw new IOException("设备缓存握手失败。");
            ring = new RecorderRing(session, origin, before);
            lastReceipt = timer.Elapsed.TotalSeconds;
        }

        public Sample[] Read(CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            if (disposed) throw new ObjectDisposedException("AndroidRecorder");
            if (ring == null) Start(token);
            try
            {
                if (disconnected)
                {
                    if (!link.Reconnect(token)) return Wait();
                    string ready = link.Shell("if [ -f " + DirectoryName +
                        "/ready ]; then cat " + DirectoryName + "/ready; else echo EXPIRED; fi", token, 2500);
                    if (ready.Trim() == "EXPIRED") throw new RecorderExpiredException();
                    if (!ready.StartsWith(session + " ", StringComparison.Ordinal) ||
                        !ready.Trim().EndsWith(" " + channel, StringComparison.Ordinal))
                        throw new InvalidDataException("缓存会话已变化。");
                    disconnected = false;
                }
                string data = Request("bct " + ring.Next.ToString(CultureInfo.InvariantCulture), token);
                Sample[] rows = ring.Decode(data, timer.Elapsed.TotalSeconds);
                malformed = 0;
                if (rows.Length == 0)
                {
                    if (++empty >= 5) throw new RecorderExpiredException();
                    Status = "等待下一条设备采样";
                }
                else
                {
                    empty = 0;
                    lastReceipt = timer.Elapsed.TotalSeconds;
                    Status = null;
                }
                return rows;
            }
            catch (OperationCanceledException) { throw; }
            catch (RecorderExpiredException) { throw; }
            catch (InvalidDataException)
            {
                if (++malformed >= 3) throw;
                Status = "设备缓存响应不完整，正在重读";
                return new Sample[0];
            }
            catch (IOException) { return Wait(); }
            catch (TimeoutException) { return Wait(); }
        }

        private Sample[] Wait()
        {
            disconnected = true;
            double remaining = 120 - (timer.Elapsed.TotalSeconds - lastReceipt);
            if (remaining <= 0) throw new RecorderExpiredException();
            Status = "设备连接中断，请恢复 ADB 连接 · 等待补录 " + Math.Ceiling(remaining) + " 秒";
            return new Sample[0];
        }

        public void Dispose()
        {
            if (disposed) return;
            disposed = true;
            if (!created) return;
            // The worker removes only its own files. If the phone is offline,
            // its independent 125-second lease provides bounded cleanup.
            if (channel != null)
            {
                try { Request("stop", CancellationToken.None); return; }
                catch (Exception) { }
            }
            try
            {
                link.Shell("cd " + DirectoryName + " || exit 0; : > stop; " +
                    "if [ ! -f ready ]; then rm -f worker.zip stop; rmdir " + DirectoryName +
                    " 2>/dev/null; fi", CancellationToken.None, 2500);
            }
            catch (Exception) { }
        }
    }
}
