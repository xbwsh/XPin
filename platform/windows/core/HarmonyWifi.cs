using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    public static partial class Tools
    {
        internal static List<string> HarmonyEndpoints(Device usb, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            if (usb == null || usb.Platform != "Harmony" || usb.Wireless || String.IsNullOrWhiteSpace(usb.Id) ||
                !Regex.IsMatch(usb.Serial ?? "", @"\A[0-9a-f]{64}\z") || usb.Serial == new string('0', 64))
                throw new IOException("请先通过 USB 连接鸿蒙手机，允许调试后重新查找设备。");

            // Shell verifies bm get -u in the same request. This read never changes
            // hdcd settings and only inspects the phone's own Wi-Fi interface.
            const string command =
                "ifconfig wlan0 2>/dev/null || ip -4 addr show dev wlan0 2>/dev/null; " +
                "echo \"XPIN_HDC_PORT=$(param get persist.hdc.port 2>/dev/null)\"; " +
                "netstat -lntp 2>/dev/null | grep '/hdcd$' || true";
            return ParseHarmonyEndpoints(Shell(usb, command, token));
        }

        private static bool HarmonyPrivateAddress(string host)
        {
            IPAddress ip;
            if (!IPAddress.TryParse(host, out ip) || ip.ToString() != host) return false;
            byte[] bytes = ip.GetAddressBytes();
            return bytes.Length == 4 && (bytes[0] == 10 ||
                (bytes[0] == 172 && bytes[1] >= 16 && bytes[1] <= 31) ||
                (bytes[0] == 192 && bytes[1] == 168));
        }

        private static bool HarmonyPort(string raw, out ushort port)
        {
            return UInt16.TryParse(raw, NumberStyles.None, CultureInfo.InvariantCulture, out port) &&
                port > 0 && port.ToString(CultureInfo.InvariantCulture) == raw;
        }

        private static List<string> ParseHarmonyEndpoints(string output)
        {
            string[] lines = output.Split('\n');
            var hosts = new HashSet<string>();
            const string prefix = "XPIN_HDC_PORT=";
            ushort configured = 0;
            foreach (var raw in lines)
            {
                string line = raw.Trim();
                if (line.StartsWith(prefix, StringComparison.Ordinal))
                {
                    ushort port;
                    if (HarmonyPort(line.Substring(prefix.Length), out port)) configured = port;
                    continue;
                }
                // ifconfig: inet addr:192.168.1.2 ...   ip: inet 192.168.1.2/24 ...
                var match = Regex.Match(line, @"^inet\s+(?:addr:\s*)?([0-9.]+)(?:/(?:[0-9]|[12][0-9]|3[0-2]))?(?:\s|$)");
                if (match.Success && HarmonyPrivateAddress(match.Groups[1].Value)) hosts.Add(match.Groups[1].Value);
            }
            if (hosts.Count == 0)
                throw new IOException("未读到鸿蒙手机的 Wi-Fi 局域网地址，请检查 Wi-Fi 连接或使用手动连接。");
            if (hosts.Count > 1)
                throw new IOException("鸿蒙手机有多个 Wi-Fi 地址，请核对无线调试页面后手动连接。");
            string host = hosts.Single();

            // Never derive the HDC port from an anonymous listener. Do not try
            // arbitrary ports when the device reports several hdcd listeners.
            var listeners = new HashSet<ushort>();
            foreach (var raw in lines)
            {
                var fields = Regex.Split(raw.Trim(), @"\s+");
                if (fields.Length < 7 || (fields[0] != "tcp" && fields[0] != "tcp6") ||
                    fields[5] != "LISTEN" || !fields[fields.Length - 1].EndsWith("/hdcd", StringComparison.Ordinal)) continue;
                int colon = fields[3].LastIndexOf(':');
                if (colon <= 0) continue;
                string bind = fields[3].Substring(0, colon);
                if (bind != host && bind != "0.0.0.0" && bind != "::" && bind != "[::]") continue;
                ushort port;
                if (HarmonyPort(fields[3].Substring(colon + 1), out port)) listeners.Add(port);
            }
            ushort preferred = listeners.Count == 1 ? listeners.Single() : configured;
            var endpoints = new List<string>();
            if (preferred != 0 && preferred != 5555)
                endpoints.Add(host + ":" + preferred.ToString(CultureInfo.InvariantCulture));
            endpoints.Add(host + ":5555");
            return endpoints;
        }

        internal static void TestHarmonyWifi()
        {
            const string address = "    inet 192.168.1.2/24 scope global wlan0\r\n";
            const string configured = "XPIN_HDC_PORT=38457\n";
            const string listener = "tcp 0 0 0.0.0.0:45678 0.0.0.0:* LISTEN 126/hdcd\n";
            const string fallback = "192.168.1.2:5555";
            var expected = new[] { "192.168.1.2:38457", fallback };
            if (!ParseHarmonyEndpoints(address + configured + listener).SequenceEqual(new[] { "192.168.1.2:45678", fallback }) ||
                !ParseHarmonyEndpoints(address + configured + listener + listener.Replace("45678", "5555")).SequenceEqual(expected) ||
                !ParseHarmonyEndpoints(address + configured + listener.Replace("hdcd", "httpd") +
                    listener.Replace("0.0.0.0", "127.0.0.1")).SequenceEqual(expected) ||
                ParseHarmonyEndpoints("inet addr:10.2.3.4  Mask:255.0.0.0\nXPIN_HDC_PORT=5555").Single() != "10.2.3.4:5555" ||
                ParseHarmonyEndpoints("inet 172.31.0.1/16\nXPIN_HDC_PORT=65536").Single() != "172.31.0.1:5555" ||
                ParseHarmonyEndpoints(address + "XPIN_HDC_PORT=1234;ls").Single() != fallback)
                throw new Exception("HDC 无线调试端口选择错误。");
            foreach (string invalid in new[] { "", "inet 127.0.0.1", "inet 172.32.1.2", "inet 192.168.1.999",
                "inet 10.1", "inet6 fe80::1", "inet 192.168.1.2/99", address + "inet 10.0.0.1" })
            {
                try { ParseHarmonyEndpoints(invalid); }
                catch (IOException) { continue; }
                throw new Exception("未拒绝无效或不明确的鸿蒙无线地址。");
            }
        }
    }
}
