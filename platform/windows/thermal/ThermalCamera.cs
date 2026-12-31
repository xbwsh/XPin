using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    // DirectShow packet copy only. A color conversion destroys the temperature matrix.
    static class ThermalCamera
    {
        internal static string Find()
        {
            string app = AppDomain.CurrentDomain.BaseDirectory;
            foreach (string candidate in new[] { Tools.ToolDirectory, Path.Combine(app, "tools"), app }
                .Concat((Environment.GetEnvironmentVariable("PATH") ?? "").Split(';')))
            {
                string dir = (candidate ?? "").Trim().Trim('"');
                if (!Regex.IsMatch(dir, @"^[a-zA-Z]:[\\/]") || dir.IndexOfAny(Path.GetInvalidPathChars()) >= 0)
                    continue;
                string path = Path.Combine(dir, "ffmpeg.exe");
                if (File.Exists(path)) return path;
            }
            throw new FileNotFoundException("请将支持 DirectShow 的 ffmpeg.exe 放到应用的 tools 目录或 PATH");
        }

        // Bind the friendly name and the hardware path to the same DirectShow video entry.
        // Never fall back to a default webcam, a name alone or an audio endpoint.
        internal static string Select(string listing)
        {
            string result = null;
            bool candidate = false, videoSection = false;
            foreach (var line in listing.Split('\n'))
            {
                // FFmpeg 4 groups entries under video/audio headings. Recent
                // versions annotate each name individually instead.
                if (line.Contains("DirectShow video devices")) { videoSection = true; candidate = false; continue; }
                if (line.Contains("DirectShow audio devices")) { videoSection = false; candidate = false; continue; }
                var match = Regex.Match(line, @"\]\s+""([^""]+)""(?:\s+\((video|audio|none)\))?\s*$");
                if (match.Success)
                {
                    candidate = (match.Groups[2].Success ? match.Groups[2].Value == "video" : videoSection) &&
                        Regex.IsMatch(match.Groups[1].Value, @"^(Iray\s+)?MCamera$", RegexOptions.IgnoreCase);
                    continue;
                }
                if (!line.Contains("Alternative name")) continue;
                var name = Regex.Match(line, @"Alternative name\s+""([^""]+)""").Groups[1].Value;
                if (candidate && Regex.IsMatch(name,
                    @"^@device_pnp_\\\\\?\\usb#vid_12d1&pid_4323(?:&mi_[0-9a-f]{2})?#[a-z0-9_&.{}#\\-]+$",
                    RegexOptions.IgnoreCase))
                {
                    if (result != null) throw new IOException("请仅连接一台 Iray MCamera 热像仪");
                    result = name;
                }
                candidate = false;
            }
            if (result == null) throw new IOException("没有找到 Iray MCamera (12d1:4323)。请在 C200 Pro 启用「USB 相机」。");
            return result;
        }

        static Process Start(string file, string args)
        {
            return Process.Start(new ProcessStartInfo(file, "-nostdin -hide_banner -nostats " + args)
            {
                UseShellExecute = false, CreateNoWindow = true, WorkingDirectory = Path.GetDirectoryName(file),
                RedirectStandardOutput = true, RedirectStandardError = true, StandardErrorEncoding = Encoding.UTF8
            });
        }
        static void Stop(Process p)
        {
            try { if (!p.HasExited) p.Kill(); }
            catch (InvalidOperationException) { }
            catch (System.ComponentModel.Win32Exception) { }
        }
        static string Probe(string file, string args, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            using (var p = Start(file, "-f dshow " + args))
            using (token.Register(() => Stop(p)))
            {
                var output = p.StandardError.ReadToEndAsync();
                p.BeginOutputReadLine();
                if (!p.WaitForExit(7000))
                {
                    Stop(p);
                    throw new TimeoutException("读取 DirectShow 设备信息超时");
                }
                token.ThrowIfCancellationRequested();
                // Listing is a diagnostic operation. FFmpeg can return non-zero by design.
                return output.GetAwaiter().GetResult();
            }
        }

        public static void Run(CancellationToken token, Action<ThermalFrame> emit)
        {
            string file = Find();
            string name = Select(Probe(file, "-list_devices true -i dummy", token));
            string input = "-i video=\"" + name + "\"";
            string options = Probe(file, "-list_options true " + input, token);
            if (!Regex.IsMatch(options, @"pixel_format=yuyv422\b[^\r\n]*\b640x480\b"))
                throw new IOException("未找到原生 640 × 480 YUY2 格式，请检查相机权限和设备占用");
            token.ThrowIfCancellationRequested();
            using (var p = Start(file, "-loglevel error -f dshow -video_size 640x480 -pixel_format yuyv422 " +
                input + " -map 0:v:0 -an -c:v copy -f rawvideo pipe:1"))
            using (var deadline = CancellationTokenSource.CreateLinkedTokenSource(token))
            using (deadline.Token.Register(() => Stop(p)))
            {
                try
                {
                    p.BeginErrorReadLine();
                    deadline.CancelAfter(10000);
                    var source = p.StandardOutput.BaseStream;
                    var bytes = new byte[640 * 480 * 2];
                    ThermalFrame last = null;
                    while (!deadline.IsCancellationRequested)
                    {
                        int n = 0;
                        while (n < bytes.Length)
                        {
                            int received = source.Read(bytes, n, bytes.Length - n);
                            if (received == 0) break;
                            n += received;
                        }
                        if (n != bytes.Length) break;
                        var frame = ThermalFrame.Decode(bytes, 1280, last, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
                        if (frame == null) continue;
                        last = frame;
                        deadline.CancelAfter(4000);
                        emit(frame);
                    }
                    token.ThrowIfCancellationRequested();
                    if (deadline.IsCancellationRequested)
                        throw new TimeoutException(last == null ? "10 秒内未收到有效温度帧，请检查相机模式和固件" :
                            "4 秒内没有新温度帧，热像已停止");
                    throw new IOException("相机已断开或 DirectShow 读取失败");
                }
                finally { Stop(p); }
            }
        }
    }
}
