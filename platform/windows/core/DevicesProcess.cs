using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace XPin
{
    public static partial class Tools
    {
        public static string ToolDirectory;
        static readonly string BundledAdb = Path.Combine(AppDomain.CurrentDomain.BaseDirectory,
            @"tools\platform-tools\adb.exe");
        // A sampling tick can issue several shell commands. Search SDK
        // directories once per scan, then reuse the same HDC client.
        static volatile string scannedHdc;

        internal static bool Absolute(string path)
        {
            return !String.IsNullOrWhiteSpace(path) && Regex.IsMatch(path, @"^(?:[a-zA-Z]:[\\/]|\\\\)") &&
                path.IndexOfAny(Path.GetInvalidPathChars()) < 0;
        }

        static IEnumerable<string> HdcFolders(string root)
        {
            root = (root ?? "").Trim().Trim('"');
            if (!Absolute(root)) yield break;
            if (root.EndsWith(@"\hdc.exe", StringComparison.OrdinalIgnoreCase) ||
                root.EndsWith("/hdc.exe", StringComparison.OrdinalIgnoreCase))
                root = Path.GetDirectoryName(root);
            yield return root;
            foreach (string suffix in new[] { "hdc", "toolchains", @"openharmony\toolchains",
                @"harmonyos\toolchains", @"default\openharmony\toolchains", @"default\harmonyos\toolchains",
                @"sdk\default\openharmony\toolchains", @"sdk\default\harmonyos\toolchains",
                @"command-line-tools\sdk\default\openharmony\toolchains" })
                yield return Path.Combine(root, suffix);
        }

        // OpenHarmony's SDK manager may put each API level in a separate
        // directory. Probe only known SDK roots and numeric version folders.
        static IEnumerable<string> SdkFolders(string root)
        {
            foreach (string dir in HdcFolders(root)) yield return dir;
            if (!Absolute(root) || !Directory.Exists(root)) yield break;
            string[] folders;
            try { folders = Directory.GetDirectories(root); }
            catch (IOException) { yield break; }
            catch (UnauthorizedAccessException) { yield break; }
            foreach (var folder in folders.Where(d => Regex.IsMatch(Path.GetFileName(d), @"^\d+(\.\d+)*$"))
                .OrderByDescending(d => d.Length).ThenByDescending(d => d))
            {
                yield return Path.Combine(folder, "toolchains");
                yield return Path.Combine(folder, @"openharmony\toolchains");
                yield return Path.Combine(folder, @"harmonyos\toolchains");
            }
        }

        private static IEnumerable<string> SearchDirectories(string tool)
        {
            string custom = ToolDirectory;
            string app = AppDomain.CurrentDomain.BaseDirectory;
            foreach (string entry in new[] { custom, Path.Combine(app, "tools"), app })
            {
                string folder = (entry ?? "").Trim().Trim('"');
                if (!Absolute(folder)) continue;
                if (tool == "hdc")
                {
                    foreach (string dir in HdcFolders(folder)) yield return dir;
                    continue;
                }
                if (tool == "adb") yield return Path.Combine(folder, "platform-tools");
                yield return folder;
                if (tool == "idevice_id" || tool == "ideviceinfo")
                {
                    yield return Path.Combine(folder, "libimobiledevice");
                    yield return Path.Combine(folder, @"libimobiledevice\bin");
                }
            }
            foreach (string dir in (Environment.GetEnvironmentVariable("PATH") ?? "").Split(';'))
                yield return dir;
            if (tool == "adb")
            {
                foreach (string root in new[] { Environment.GetEnvironmentVariable("ANDROID_HOME"),
                    Environment.GetEnvironmentVariable("ANDROID_SDK_ROOT"),
                    Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Android\Sdk") })
                    if (!String.IsNullOrEmpty(root)) yield return Path.Combine(root, "platform-tools");
            }
            if (tool == "hdc")
            {
                string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                string programs = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
                foreach (string root in new[] { Environment.GetEnvironmentVariable("HDC_SDK_PATH"),
                    Environment.GetEnvironmentVariable("DEVECO_SDK_HOME"),
                    Environment.GetEnvironmentVariable("OHOS_SDK_HOME"),
                    Environment.GetEnvironmentVariable("HARMONYOS_SDK_HOME"),
                    Environment.GetEnvironmentVariable("DEVECO_STUDIO_HOME"),
                    Path.Combine(programs, @"Huawei\DevEco Studio\sdk"),
                    Path.Combine(programs, @"Huawei\DevEco Studio\tools"),
                    Path.Combine(local, @"Huawei\Sdk"), Path.Combine(local, @"OpenHarmony\Sdk"),
                    Path.Combine(local, @"Programs\Huawei\DevEco Studio\sdk") })
                    foreach (string dir in SdkFolders(root)) yield return dir;
                // Prefer an installed DevEco client for vendor-specific devices.
                yield return Path.Combine(app, @"tools\openharmony");
            }
        }

        static bool IsBundledAdb(string file)
        {
            return String.Equals(Path.GetFullPath(file), BundledAdb, StringComparison.OrdinalIgnoreCase);
        }

        static string ValidAdb(string file)
        {
            if (IsBundledAdb(file))
            {
                foreach (string dependency in new[] { "AdbWinApi.dll", "AdbWinUsbApi.dll" })
                    if (!File.Exists(Path.Combine(Path.GetDirectoryName(file), dependency)))
                        throw new FileNotFoundException("内置 ADB 缺少 " + dependency +
                            "，请完整解压 tools\\platform-tools 文件夹。");
            }
            return file;
        }

        internal static string Find(string tool)
        {
            if (tool != "adb" && tool != "hdc" && tool != "idevice_id" && tool != "ideviceinfo")
                throw new ArgumentException("不支持的设备工具。");
            if (tool == "adb")
            {
                string adb = (Environment.GetEnvironmentVariable("XPIN_ADB") ?? "").Trim().Trim('"');
                if (adb.Length != 0)
                {
                    if (Absolute(adb) && adb.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) && File.Exists(adb))
                        return ValidAdb(adb);
                    throw new FileNotFoundException("请检查 XPIN_ADB，它必须指向 adb.exe 的绝对路径。");
                }
            }
            if (tool == "hdc")
            {
                string hdc = (Environment.GetEnvironmentVariable("XPIN_HDC") ?? "").Trim().Trim('"');
                if (hdc.Length != 0)
                {
                    if (Absolute(hdc) && hdc.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) && File.Exists(hdc))
                        return hdc;
                    throw new FileNotFoundException("请检查 XPIN_HDC，它必须指向 hdc.exe 的绝对路径。");
                }
                string cached = scannedHdc;
                if (cached != null && File.Exists(cached)) return cached;
            }
            foreach (string candidate in SearchDirectories(tool).Distinct(StringComparer.OrdinalIgnoreCase))
            {
                string dir = candidate.Trim().Trim('"');
                // Ignore relative PATH entries. Never search the user's current directory.
                if (!Absolute(dir)) continue;
                string file = Path.Combine(dir, tool + ".exe");
                if (!File.Exists(file)) continue;
                if (tool == "adb") return ValidAdb(file);
                if (tool == "hdc")
                {
                    if (dir.Equals(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, @"tools\openharmony"),
                        StringComparison.OrdinalIgnoreCase) && !File.Exists(Path.Combine(dir, "libusb_shared.dll")))
                        throw new FileNotFoundException("请从完整便携包中恢复 tools\\openharmony\\libusb_shared.dll。");
                    scannedHdc = file;
                }
                return file;
            }
            if (tool == "hdc") throw new FileNotFoundException(
                "未找到 hdc.exe。请使用完整便携包，或将 DevEco SDK 的 toolchains 目录放入 tools。");
            if (tool == "adb") throw new FileNotFoundException(
                "未找到 adb.exe。请完整解压便携包中的 tools\\platform-tools 文件夹。");
            throw new FileNotFoundException("未找到 " + tool + ".exe，请检查工具目录或 PATH。");
        }

        // Windows CRT argv rules. cmd.exe is never involved; the remote shell
        // command (including quotes, pipes and newlines) remains a single argv.
        private static string Quote(string arg)
        {
            if (arg == null || arg.IndexOf('\0') >= 0) throw new ArgumentException("设备工具参数无效。");
            var text = new StringBuilder("\"");
            int slashes = 0;
            foreach (char c in arg)
            {
                if (c == '\\') { slashes++; continue; }
                text.Append('\\', c == '"' ? 2 * slashes + 1 : slashes);
                text.Append(c);
                slashes = 0;
            }
            return text.Append('\\', 2 * slashes).Append('"').ToString();
        }

        public static string Run(string tool, string[] args, CancellationToken token, int timeoutMs = 5000)
        {
            return Execute(tool, args, token, timeoutMs, null);
        }

        private static string Execute(string tool, string[] args, CancellationToken token, int timeoutMs, string input,
            ScanStatus scan = null)
        {
            token.ThrowIfCancellationRequested();
            var elapsed = Stopwatch.StartNew();
            string path = Find(tool);
            if (tool == "adb")
            {
                if (scan != null) scan.AdbBundled = IsBundledAdb(path);
                CheckServer(path, token, timeoutMs);
            }
            string output = Invoke(path, args, token, timeoutMs - (int)elapsed.ElapsedMilliseconds, input);
            if (tool == "hdc" && args.Length == 2 && args[0] == "tconn" && PortRefused(false, output))
                throw new PortClosed();
            if (tool == "hdc" && Regex.IsMatch(output, @"^\s*(?:\[(?:Fail|Error)\]|connect failed|no target|target not found)", RegexOptions.IgnoreCase))
                throw new IOException("HDC 无法访问设备，请检查调试授权和连接状态。");
            return output;
        }

        private static string Invoke(string path, string[] args, CancellationToken token, int timeoutMs, string input)
        {
            token.ThrowIfCancellationRequested();
            string tool = Path.GetFileName(path);
            if (timeoutMs <= 0) throw new TimeoutException(tool + " 超时。");
            var timer = Stopwatch.StartNew();
            var settings = new ProcessStartInfo(path, String.Join(" ", args.Select(Quote))) {
                WorkingDirectory = Path.GetDirectoryName(path), UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8
            };
            using (var child = new Process { StartInfo = settings })
            {
                child.Start();
                try
                {
                    Task<string> stdout = ReadOutput(child.StandardOutput);
                    Task<string> stderr = ReadOutput(child.StandardError);
                    using (var writer = child.StandardInput)
                    {
                        if (input != null) writer.WriteLine(input);
                    }
                    // A helper may spawn a long-lived daemon that inherits a pipe.
                    // The same deadline applies to both the client and its output.
                    while (!child.HasExited || !stdout.IsCompleted || !stderr.IsCompleted)
                    {
                        token.ThrowIfCancellationRequested();
                        if (stdout.IsFaulted || stderr.IsFaulted) throw new IOException(tool + " 输出异常或过大。");
                        if (timer.ElapsedMilliseconds >= timeoutMs) throw new TimeoutException(tool + " 超时，请检查设备连接。");
                        if (child.HasExited) Thread.Sleep(5);
                        else child.WaitForExit(40);
                    }
                    token.ThrowIfCancellationRequested();
                    string output = stdout.GetAwaiter().GetResult().Replace("\r", "");
                    string error = stderr.GetAwaiter().GetResult().Trim();
                    if (child.ExitCode == 0)
                    {
                        // Some Windows builds print a refused connection on stderr
                        // even when the connect command returns a zero exit code.
                        if (args.Length == 2 && (args[0] == "connect" || args[0] == "tconn") &&
                            String.IsNullOrWhiteSpace(output)) return error;
                        return output;
                    }
                    if (child.ExitCode == unchecked((int)0xc0000135) || child.ExitCode == unchecked((int)0xc000007b))
                    {
                        if (tool.Equals("hdc.exe", StringComparison.OrdinalIgnoreCase))
                            throw new IOException("HDC 依赖缺失或架构错误。请保留同版本的 hdc.exe 和 libusb_shared.dll。");
                        if (tool.Equals("adb.exe", StringComparison.OrdinalIgnoreCase))
                            throw new IOException("ADB 依赖缺失或架构错误。请恢复同版本的 AdbWinApi.dll 和 AdbWinUsbApi.dll。");
                    }
                    if (input != null) throw new IOException("配对失败，请检查配对地址和配对码。");
                    if (error.Length == 0) error = output.Trim();
                    if (error.Length > 240) error = error.Substring(0, 240);
                    throw new IOException(tool + " 执行失败（" + child.ExitCode + "）" + error);
                }
                finally
                {
                    // Only ever stop our own short-lived CLI, never a shared server.
                    try { if (!child.HasExited) child.Kill(); }
                    catch (InvalidOperationException) { }
                    catch (System.ComponentModel.Win32Exception) { }
                }
            }
        }

        private static async Task<string> ReadOutput(StreamReader reader)
        {
            var text = new StringBuilder();
            char[] buffer = new char[8192];
            int length;
            while ((length = await reader.ReadAsync(buffer, 0, buffer.Length).ConfigureAwait(false)) > 0)
            {
                if (text.Length + length > 16 * 1024 * 1024) throw new IOException("设备工具输出过大。");
                text.Append(buffer, 0, length);
            }
            return text.ToString();
        }

        private static string checkedAdb;
        private static DateTime checkedStamp;
        private static int clientVersion;
        private static readonly object versionLock = new object();

        // An incompatible adb client can kill an existing server during negotiation.
        // Query the loopback smart socket first, following SharedADBCheck.swift.
        private static void CheckServer(string path, CancellationToken token, int timeoutMs)
        {
            int port;
            string host = Environment.GetEnvironmentVariable("ANDROID_ADB_SERVER_ADDRESS") ?? "127.0.0.1";
            if (Environment.GetEnvironmentVariable("ADB_SERVER_SOCKET") != null ||
                (host != "localhost" && host != "127.0.0.1") ||
                !Int32.TryParse(Environment.GetEnvironmentVariable("ANDROID_ADB_SERVER_PORT") ?? "5037", out port) ||
                port < 1 || port > 65535)
                throw new IOException("请使用本机 ADB 服务和有效的 TCP 端口。");

            int server;
            try
            {
                using (var client = new TcpClient())
                using (token.Register(client.Close))
                {
                    // Windows can take just over two seconds to report a refused
                    // loopback connection when the server hasn't started yet.
                    int limit = Math.Max(1, Math.Min(3500, timeoutMs));
                    var pending = client.BeginConnect(IPAddress.Loopback, port, null, null);
                    using (var handle = pending.AsyncWaitHandle)
                    {
                        if (!handle.WaitOne(limit)) throw new TimeoutException("连接本机 ADB 服务超时。");
                        client.EndConnect(pending);
                    }
                    using (NetworkStream stream = client.GetStream())
                    {
                        stream.ReadTimeout = stream.WriteTimeout = limit;
                        stream.Write(Encoding.ASCII.GetBytes("000chost:version"), 0, 16);
                        byte[] bytes = new byte[12];
                        int offset = 0;
                        while (offset < bytes.Length)
                        {
                            int count = stream.Read(bytes, offset, bytes.Length - offset);
                            if (count == 0) throw new EndOfStreamException();
                            offset += count;
                        }
                        if (Encoding.ASCII.GetString(bytes, 0, 8) != "OKAY0004" ||
                            !Int32.TryParse(Encoding.ASCII.GetString(bytes, 8, 4), NumberStyles.AllowHexSpecifier,
                                CultureInfo.InvariantCulture, out server) || server <= 0)
                            throw new InvalidDataException();
                    }
                }
            }
            catch (Exception e)
            {
                token.ThrowIfCancellationRequested();
                var socket = e as SocketException;
                if (socket != null && socket.SocketErrorCode == SocketError.ConnectionRefused) return;
                throw new IOException("无法核实本机 ADB 服务版本，已保留现有连接。", e);
            }

            lock (versionLock)
            {
                DateTime stamp = File.GetLastWriteTimeUtc(path);
                if (checkedAdb != path || checkedStamp != stamp)
                {
                    string output = Invoke(path, new[] { "version" }, token, Math.Min(2000, timeoutMs), null);
                    Match match = Regex.Match(output, @"^Android Debug Bridge version \d+\.\d+\.(\d+)\b");
                    int version;
                    if (!Int32.TryParse(match.Groups[1].Value, out version)) throw new IOException("无法核实 ADB 客户端版本。");
                    checkedAdb = path;
                    checkedStamp = stamp;
                    clientVersion = version;
                }
                if (clientVersion != server) throw new IOException("ADB 客户端与服务版本不同，已保留其他工具的连接。");
            }
        }
    }
}
