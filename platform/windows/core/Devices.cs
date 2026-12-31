using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    public sealed class Device
    {
        public string Platform, Id, Name, Serial;
        internal string Transport;
        internal bool AppleBridge;
        public string Layer { get; set; }
        public bool Wireless;

        public override string ToString()
        {
            return Name + "  ·  " + Platform + "  ·  " + (Wireless ? "Wi-Fi" : "USB") +
                (Id == Name ? "" : "  ·  " + Id);
        }
    }

    internal sealed class ScanStatus
    {
        internal bool Adb, AdbBundled, Hdc, Apple;
        internal string AppleProvider = "";
        internal readonly List<string> Failed = new List<string>();
    }

    public static partial class Tools
    {
        // Read hardware identity in the same shell as each payload. The USB
        // transport or wireless address alone can be reused by a different phone.
        private const string Separator = "XPIN_DATA_BEGIN";

        private static string VerifiedRead(Device device, string command, CancellationToken token, int timeoutMs)
        {
            bool android = device.Platform == "Android";
            if ((!android && device.Platform != "Harmony") || !ValidId(device.Id))
                throw new ArgumentException("无效的设备或调试通道。");
            string identity = android ? "getprop ro.serialno" : "bm get -u";
            string output = Run(android ? "adb" : "hdc", new[] {
                android ? "-s" : "-t", device.Id, "shell", identity + "; echo " + Separator + "; " + command
            }, token, timeoutMs);
            return Payload(device, output);
        }

        private static string Payload(Device device, string output)
        {
            string split = "\n" + Separator + "\n";
            int end = output.IndexOf(split, StringComparison.Ordinal);
            string identity = end < 0 ? "" : output.Substring(0, end).Trim();
            if (device.Platform == "Harmony")
            {
                identity = Regex.Match(identity, @"(?im)^[ \t]*([a-f0-9]{64})[ \t]*$").Groups[1].Value.ToLowerInvariant();
                if (identity == new string('0', 64)) identity = "";
            }
            if (!ValidId(identity) || identity.Equals("unknown", StringComparison.OrdinalIgnoreCase) ||
                (device.Serial != null && device.Serial != identity))
                throw new IOException(device.Platform + " 设备身份已变化或无法核实，请重新查找设备。");
            device.Serial = identity;
            return output.Substring(end + split.Length);
        }

        public static string Shell(Device device, string command, CancellationToken token, int timeoutMs = 5000)
        {
            if (String.IsNullOrWhiteSpace(device.Serial)) throw new IOException("请先查找并选择设备。");
            return VerifiedRead(device, command, token, timeoutMs);
        }

        private static bool ValidId(string id)
        {
            return !String.IsNullOrEmpty(id) && id[0] != '-' && id.Length <= 255 &&
                !id.Any(c => Char.IsControl(c) || Char.IsWhiteSpace(c));
        }

        private static List<Device> Targets(string platform, string output, List<string> notices)
        {
            var result = new List<Device>();
            bool android = platform == "Android";
            bool recognized = android ? output.Contains("List of devices attached") :
                Regex.IsMatch(output, @"(?i)^\s*\[empty\](?:\s+hdc)?\s*$");
            foreach (string line in output.Split('\n'))
            {
                string[] parts = Regex.Split(line.Trim(), @"\s+");
                if (parts.Length < (android ? 2 : 3) || !ValidId(parts[0])) continue;
                string id = parts[0], state = parts[android ? 1 : 2].ToLowerInvariant();
                bool wireless;
                if (android)
                {
                    if (state != "device" && state != "offline" && state != "unauthorized") continue;
                    wireless = id.Contains(":") || id.Contains("_adb-tls-connect._tcp") || id.EndsWith("._adb._tcp");
                }
                else
                {
                    // Windows HDC can list idle serial ports even with no phones.
                    if (parts[1].Equals("UART", StringComparison.OrdinalIgnoreCase))
                    {
                        recognized = true;
                        continue;
                    }
                    if (!Regex.IsMatch(parts[1], @"(?i)^(USB|TCP|TCP/IP|WI-?FI)$")) continue;
                    wireless = !String.Equals(parts[1], "USB", StringComparison.OrdinalIgnoreCase);
                }
                recognized = true;
                if (state != (android ? "device" : "connected"))
                {
                    notices.Add(platform + " " + id + (state.StartsWith("unauthor") || state == "unauthed" ?
                        " 请解锁手机并允许调试。" : " 离线或不可用。"));
                    continue;
                }
                if (result.Any(d => d.Id == id)) continue;
                string model = android ? parts.FirstOrDefault(p => p.StartsWith("model:")) : null;
                string transport = android ? parts.FirstOrDefault(p => Regex.IsMatch(p, @"\Atransport_id:[1-9][0-9]{0,18}\z")) : null;
                result.Add(new Device { Platform = platform, Id = id, Wireless = wireless,
                    Transport = transport == null ? null : transport.Substring("transport_id:".Length),
                    Name = model == null ? id : model.Substring(6).Replace('_', ' ') });
            }
            if (!recognized) throw new IOException("无法读取 " + platform + " 设备列表。");
            return result;
        }

        private static IEnumerable<Device> AppleTargets(bool wireless, string output)
        {
            foreach (string line in output.Split('\n'))
            {
                string id = line.Trim();
                if (Regex.IsMatch(id, @"(?i)^(?:[0-9a-f]{40}|[0-9a-f]{8}-[0-9a-f]{16})$"))
                    yield return new Device { Platform = "iOS", Id = id, Serial = id, Name = "iPhone / iPad", Wireless = wireless };
            }
        }

        private static void Describe(Device device, CancellationToken token, List<string> notices = null)
        {
            string response;
            switch (device.Platform)
            {
                case "Android":
                    response = VerifiedRead(device, "getprop ro.product.marketname; getprop ro.product.model", token, 3500);
                    break;
                case "Harmony":
                    response = VerifiedRead(device, "param get const.product.name; param get const.product.model", token, 3500);
                    break;
                default:
                    if (device.AppleBridge)
                    {
                        response = AppleName(device, token, notices);
                        break;
                    }
                    string[] args = device.Wireless ? new[] { "-n", "-u", device.Id, "-k", "DeviceName" } :
                        new[] { "-u", device.Id, "-k", "DeviceName" };
                    response = Run("ideviceinfo", args, token, 3500);
                    break;
            }
            string name = response.Split('\n').Select(row => row.Trim()).FirstOrDefault(row =>
                row.Length > 0 && row.Length <= 100 && !row.StartsWith("Get parameter") &&
                !row.Equals("unknown", StringComparison.OrdinalIgnoreCase) && !row.Any(Char.IsControl));
            if (name != null) device.Name = name;
        }

        public static List<Device> Discover(bool includeIOS, List<string> notices, CancellationToken token)
        {
            return Discover(includeIOS, notices, token, new ScanStatus());
        }

        internal static List<Device> Discover(bool includeIOS, List<string> notices, CancellationToken token,
            ScanStatus status)
        {
            var candidates = new List<Device>();
            var result = new List<Device>();
            scannedHdc = null;
            // A new PC needs time for the loopback check and ADB's first server startup.
            status.Adb = Probe("Android", status, notices, () =>
                candidates.AddRange(Targets("Android",
                    Execute("adb", new[] { "devices", "-l" }, token, 10000, null, status), notices)));
            status.Hdc = Probe("HarmonyOS", status, notices, () =>
                candidates.AddRange(Targets("Harmony", Run("hdc", new[] { "list", "targets", "-v" }, token), notices)));
            if (includeIOS) status.Apple = Probe("iOS", status, notices, () =>
                candidates.AddRange(AppleDevices(status, notices, token)));
            foreach (Device candidate in candidates)
            {
                token.ThrowIfCancellationRequested();
                try
                {
                    bool duplicate = candidate.AppleBridge && result.Any(d => d.AppleBridge && d.Serial == candidate.Serial);
                    Describe(candidate, token, duplicate ? null : notices);
                    result.Add(candidate);
                }
                catch (OperationCanceledException) { throw; }
                catch (Exception e) { notices.Add(candidate.Platform + " · " + e.Message); }
            }
            return result;
        }

        static bool Probe(string platform, ScanStatus status, List<string> notices, Action query)
        {
            try { query(); return true; }
            catch (OperationCanceledException) { throw; }
            catch (Exception e)
            {
                if (!(e is FileNotFoundException)) status.Failed.Add(platform);
                notices.Add(platform + " · " + e.Message);
                return false;
            }
        }

        private static string Endpoint(string raw)
        {
            string endpoint = (raw ?? "").Trim();
            string[] pair = endpoint.Split(':');
            IPAddress ip;
            ushort port;
            if (pair.Length != 2 || !IPAddress.TryParse(pair[0], out ip) || ip.ToString() != pair[0] ||
                !UInt16.TryParse(pair[1], out port) || port == 0 || port.ToString() != pair[1])
                throw new ArgumentException("请填写手机显示的 IPv4 地址和端口，例如 192.168.1.20:5555。");
            return endpoint;
        }

        public static string Connect(string platform, string endpoint, CancellationToken token)
        {
            return Connect(platform, endpoint, null, token);
        }

        public static string Reconnect(Device known, CancellationToken token)
        {
            if (String.IsNullOrWhiteSpace(known.Serial)) throw new IOException("未记录设备身份，请手动连接");
            return Connect(known.Platform, known.Id, known.Serial, token);
        }

        static string Connect(string platform, string endpoint, string serial, CancellationToken token)
        {
            var device = OpenWireless(platform, endpoint, serial, token);
            return "已连接 " + device.Name + "（" + device.Id + "）。";
        }

        internal static Device OpenWireless(string platform, string endpoint, string serial, CancellationToken token)
        {
            string address = Endpoint(endpoint);
            if (platform != "Android" && platform != "Harmony") throw new ArgumentException("不支持此平台的手动连接。");
            bool adb = platform == "Android";
            string output;
            try { output = Run(adb ? "adb" : "hdc", new[] { adb ? "connect" : "tconn", address }, token, 10000); }
            catch (IOException ex)
            {
                if (PortRefused(adb, ex.Message)) throw new PortClosed();
                throw;
            }
            if (PortRefused(adb, output)) throw new PortClosed();
            if (Regex.IsMatch(output, @"(?i)unauthorized|authenticat|permission denied|未授权"))
                throw new IOException("请解锁手机并确认无线调试授权。如需配对，请使用「无线连接」。");
            if (!Regex.IsMatch(output, adb ? @"(?im)^(?:already )?connected to " :
                @"(?im)^(?:connect ok|.*already connected|.*repeat operation)"))
                throw new IOException("无线连接失败，请确认手机已授权并检查无线调试地址和端口。");
            // Some HDC clients report "repeat operation" for a stale connection.
            // Require a real reply before showing success.
            var device = new Device { Platform = platform, Id = address, Serial = serial, Wireless = true };
            Describe(device, token);
            return device;
        }

        public static string Pair(string endpoint, string code, CancellationToken token)
        {
            if (!Regex.IsMatch(code ?? "", @"\A[0-9]{6}\z")) throw new ArgumentException("请输入手机显示的六位配对码。");
            // Avoid exposing the pairing code in the process list or diagnostics.
            string output = Execute("adb", new[] { "pair", Endpoint(endpoint) }, token, 15000, code);
            if (!Regex.IsMatch(output, @"(?i)successfully paired to "))
                throw new IOException("配对失败，请检查配对端口和配对码。");
            return "配对成功，请使用无线调试主页面的连接端口进行连接。";
        }

        public static void SelfTest()
        {
            TestAndroidWifi();
            TestHarmonyWifi();
            var notices = new List<string>();
            var android = Targets("Android", "List of devices attached\r\nabc\tdevice model:Pixel_9 transport_id:4\n" +
                "192.168.0.5:5566 device\nabc2 unauthorized\nfoo offline\n-bad device\n", notices);
            if (android.Count != 2 || notices.Count != 2 || android[0].Name != "Pixel 9" || !android[1].Wireless)
                throw new Exception("ADB 设备列表解析失败。");
            var harmony = Targets("Harmony", "foo USB Offline\nfoo USB Connected\n192.168.1.7:1234 TCP/IP Connected hdc\n", notices);
            if (harmony.Count != 2 || !harmony[1].Wireless || Targets("Harmony", "[Empty]\n\thdc", notices).Count != 0)
                throw new Exception("HDC 设备列表解析失败。");
            const string uart = "COM1\t\tUART\tReady\tunknown...\thdc\n";
            int before = notices.Count;
            if (Targets("Harmony", uart, notices).Count != 0 ||
                Targets("Harmony", uart + "ABC USB Connected phone hdc\n", notices).Single().Id != "ABC" ||
                notices.Count != before) throw new Exception("HDC 串口过滤失败。");
            if (!AppleTargets(true, "diagnostic\n00008110-00012345067890AB\n").Single().Wireless)
                throw new Exception("iOS 设备列表解析失败。");
            const string body = "\nXPIN_DATA_BEGIN\npayload";
            if (Payload(android[0], "abc" + body) != "payload" || Payload(harmony[0], new string('A', 64) + body) != "payload")
                throw new Exception("设备数据读取失败。");
            foreach (string invalid in new[] { "other" + body, "abc", "unknown" + body, "bad\nabc" + body })
            {
                try { Payload(android[0], invalid); }
                catch (IOException) { continue; }
                throw new Exception("未拒绝设备身份变化。");
            }
            foreach (string invalid in new[] { "-d", "1.2.3.4:0", "1.2.3.4:65536", "1.2.3.4:5555 & echo", "127.1:5" })
            {
                try { Endpoint(invalid); }
                catch (ArgumentException) { continue; }
                throw new Exception("未拒绝非法无线地址。");
            }
            if (Endpoint(" 192.168.1.2:54321 ") != "192.168.1.2:54321" ||
                Quote("a b\"c\\") != "\"a b\\\"c\\\\\"" || Quote("") != "\"\"")
                throw new Exception("设备命令参数测试失败。");
        }
    }
}
