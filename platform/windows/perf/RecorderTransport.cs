using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;

namespace XPin
{
    internal interface IRecorderTransport
    {
        string Shell(string command, CancellationToken token, int timeoutMs);
        void Upload(string path, byte[] archive, CancellationToken token);
        string Request(string channel, string message, CancellationToken token);
        bool Reconnect(CancellationToken token);
    }

    // SharedADBHost.swift uses one local ADB smart socket per service. The
    // recorder does not add any forwards or listen on a network interface.
    internal sealed class RecorderTransport : IRecorderTransport
    {
        private readonly Device device;
        private readonly int port;
        private static readonly Encoding Utf8 = new UTF8Encoding(false, true);

        public RecorderTransport(Device device)
        {
            this.device = device;
            int number;
            if (!Int32.TryParse(Environment.GetEnvironmentVariable("ANDROID_ADB_SERVER_PORT") ?? "5037",
                out number) || number < 1 || number > 65535) number = 0;
            port = number;
        }

        public string Shell(string command, CancellationToken token, int timeoutMs)
        {
            // Tools.Shell checks identity on return. For commands that *write*,
            // check it on the phone as well, before executing any operation.
            if (String.IsNullOrWhiteSpace(device.Serial) || port == 0) throw new IOException("无法核对缓存设备。");
            string check = "[ \"$(getprop ro.serialno)\" = " + FrameFeed.Quote(device.Serial) + " ] || exit 1; ";
            return Tools.Shell(device, check + command, token, timeoutMs);
        }

        public bool Reconnect(CancellationToken token)
        {
            // Only consider already-authorized transports. Do not create a new
            // pairing or change the debug mode in order to recover a session.
            string output = Tools.Run("adb", new[] { "devices" }, token, 3000);
            var time = Stopwatch.StartNew();
            var connected = output.Split('\n').Select(row => row.Split((char[])null, StringSplitOptions.RemoveEmptyEntries))
                .Where(fields => fields.Length == 2 && fields[1] == "device")
                .Select(fields => fields[0]).OrderByDescending(id => id == device.Id);
            foreach (string id in connected)
            {
                if (time.ElapsedMilliseconds > 3000) break;
                var candidate = new Device { Platform = "Android", Id = id, Serial = device.Serial };
                try
                {
                    if (Tools.Shell(candidate, "echo XPIN_SAME_DEVICE", token, 1500).Trim() != "XPIN_SAME_DEVICE")
                        continue;
                    device.Id = id;
                    return true;
                }
                catch (OperationCanceledException) { throw; }
                catch (IOException) { }
                catch (TimeoutException) { }
                catch (ArgumentException) { }
            }
            return false;
        }

        private static string ReadExact(Stream stream, int count)
        {
            byte[] bytes = new byte[count];
            int offset = 0;
            while (offset < count)
            {
                int n = stream.Read(bytes, offset, count - offset);
                if (n == 0) throw new EndOfStreamException();
                offset += n;
            }
            return Encoding.ASCII.GetString(bytes);
        }

        private static void Send(Stream stream, string text)
        {
            byte[] bytes = Utf8.GetBytes(text);
            stream.Write(bytes, 0, bytes.Length);
        }

        internal static void SelectService(Stream stream, string service)
        {
            int bytes = Utf8.GetByteCount(service);
            if (bytes > 65535 || service.IndexOf('\0') >= 0) throw new InvalidDataException("ADB 服务名称异常。");
            Send(stream, bytes.ToString("X4", CultureInfo.InvariantCulture) + service);
            if (ReadExact(stream, 4) != "OKAY") throw new IOException("ADB 未连接到设备缓存。");
        }

        private string Exchange(string service, int timeout, CancellationToken token, Func<Stream, string> operation)
        {
            token.ThrowIfCancellationRequested();
            using (var client = new TcpClient(AddressFamily.InterNetwork))
            using (var deadline = CancellationTokenSource.CreateLinkedTokenSource(token))
            using (deadline.Token.Register(client.Close))
            {
                deadline.CancelAfter(timeout);
                try
                {
                    client.Connect(IPAddress.Loopback, port);
                    using (var stream = client.GetStream())
                    {
                        stream.ReadTimeout = stream.WriteTimeout = timeout;
                        SelectService(stream, "host:transport:" + device.Id);
                        SelectService(stream, service);
                        return operation(stream);
                    }
                }
                catch (Exception e)
                {
                    token.ThrowIfCancellationRequested();
                    if (deadline.IsCancellationRequested) throw new TimeoutException("读取设备缓存超时。", e);
                    if (e is SocketException || e is ObjectDisposedException) throw new IOException("缓存通道已断开。", e);
                    throw;
                }
            }
        }

        // SYNC SEND v1 is supported by both protocol 39 and 41. Only the fixed
        // worker file in the private session directory is sent to the device.
        internal static void SendArchive(Stream stream, string path, byte[] data)
        {
            Guid session;
            string[] parts = path.Split('/');
            if (parts.Length != 6 || !path.StartsWith("/data/local/tmp/xpin-perf-", StringComparison.Ordinal) ||
                !Guid.TryParseExact(parts[4].Substring("xpin-perf-".Length), "D", out session) ||
                parts[5] != "worker.zip" || data.Length == 0 || data.Length > 1048576)
                throw new InvalidDataException("设备缓存文件无效。");
            byte[] destination = Utf8.GetBytes(path + ",33152"); // regular file, 0600
            using (var writer = new BinaryWriter(stream, Utf8, true))
            {
                Send(stream, "SEND");
                writer.Write(destination.Length);
                writer.Write(destination);
                for (int offset = 0; offset < data.Length; offset += 65536)
                {
                    int length = Math.Min(65536, data.Length - offset);
                    Send(stream, "DATA");
                    writer.Write(length);
                    writer.Write(data, offset, length);
                }
                Send(stream, "DONE");
                writer.Write((uint)DateTimeOffset.UtcNow.ToUnixTimeSeconds());
                writer.Flush();
                if (ReadExact(stream, 8) != "OKAY\0\0\0\0") throw new IOException("ADB 无法发送设备缓存组件。");
            }
        }

        public void Upload(string path, byte[] archive, CancellationToken token)
        {
            Exchange("sync:", 8000, token, stream => { SendArchive(stream, path, archive); return null; });
        }

        public string Request(string channel, string message, CancellationToken token)
        {
            bool stop = message.EndsWith(" stop\n", StringComparison.Ordinal);
            return Exchange("localabstract:xpin-" + channel, stop ? 1500 : 5000, token, stream =>
            {
                Send(stream, message);
                using (var buffer = new MemoryStream())
                {
                    byte[] chunk = new byte[16384];
                    for (;;)
                    {
                        int n = stream.Read(chunk, 0, chunk.Length);
                        if (n == 0) break;
                        if (buffer.Length + n > 8 * 1024 * 1024) throw new InvalidDataException("缓存回复过大。");
                        buffer.Write(chunk, 0, n);
                    }
                    if (buffer.Length == 0 && !stop) throw new EndOfStreamException();
                    return Utf8.GetString(buffer.GetBuffer(), 0, (int)buffer.Length);
                }
            });
        }
    }
}
