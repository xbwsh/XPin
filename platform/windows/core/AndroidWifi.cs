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
        // Shell verifies ro.serialno and returns the payload from that same
        // USB operation. No address from mDNS can replace the phone's address.
        internal static List<string> AndroidEndpoints(Device usb, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            if (usb == null || usb.Platform != "Android" || usb.Wireless || !ValidId(usb.Id) ||
                usb.Id.Contains(":") || usb.Id.Contains("._adb") || !ValidId(usb.Serial) ||
                usb.Serial.Equals("unknown", StringComparison.OrdinalIgnoreCase))
                throw new IOException("请先通过 USB 连接 Android 手机并允许调试，然后重新查找设备。");

            const string command = "printf 'XPIN_PORT=%s\\n' \"$(getprop service.adb.tcp.port)\"; " +
                "printf 'XPIN_TLS=%s\\n' \"$(getprop service.adb.tls.port)\"; " +
                "ip -f inet addr show wlan0 2>/dev/null || ip -f inet addr show wifi0 2>/dev/null || true";
            string payload = Shell(usb, command, token);
            string host = AndroidWifiHost(payload);
            string services = "";
            // Older ADB servers may lack mDNS. A missing listing does not
            // invalidate the current ports read directly from this phone.
            try { services = Run("adb", new[] { "mdns", "services" }, token, 3000); }
            catch (IOException) { }
            catch (TimeoutException) { }
            token.ThrowIfCancellationRequested();
            return AndroidWifiCandidates(host, usb.Serial, payload, services);
        }

        private static bool PrivateWifiHost(string host, string prefix)
        {
            IPAddress address;
            if (!IPAddress.TryParse(host, out address) || address.ToString() != host) return false;
            byte[] bytes = address.GetAddressBytes();
            if (bytes.Length != 4 || !(bytes[0] == 10 || (bytes[0] == 192 && bytes[1] == 168) ||
                (bytes[0] == 172 && bytes[1] >= 16 && bytes[1] <= 31))) return false;
            if (prefix == "") return true;
            int bits;
            if (!Int32.TryParse(prefix, NumberStyles.None, CultureInfo.InvariantCulture, out bits) ||
                bits < 1 || bits > 32) return false;
            if (bits >= 31) return true;
            // Reject network and directed broadcast addresses for the actual
            // subnet. A final octet of 0 or 255 can still be a host on a /23.
            uint mask = UInt32.MaxValue >> bits;
            uint value = ((uint)bytes[0] << 24) | ((uint)bytes[1] << 16) | ((uint)bytes[2] << 8) | bytes[3];
            return (value & mask) != 0 && (value & mask) != mask;
        }

        private static string AndroidWifiHost(string payload)
        {
            string host = null;
            // Some Android ip implementations omit the interface header when
            // the command selects a single interface. Never inspect brd/inet6.
            bool wifi = true;
            foreach (string raw in payload.Split('\n'))
            {
                string row = raw.Trim();
                Match header = Regex.Match(row, @"^[0-9]+:\s+([^:\s@]+)(?:@[^\s:]+)?:?\s+");
                if (header.Success)
                {
                    string name = header.Groups[1].Value;
                    wifi = name == "wlan0" || name == "wifi0";
                    row = row.Substring(header.Length);
                }
                if (!wifi) continue;
                Match entry = Regex.Match(row, @"^inet\s+(?:addr:)?([0-9.]+)(?:/([0-9]+))?(?:\s|$)");
                if (!entry.Success || !PrivateWifiHost(entry.Groups[1].Value, entry.Groups[2].Value)) continue;
                string ip = entry.Groups[1].Value;
                if (host != null && host != ip)
                    throw new IOException("手机有多个 Wi-Fi 地址，无法确定调试地址。请在无线调试页面查看并手动连接。");
                host = ip;
            }
            if (host == null)
                throw new IOException("未读取到手机的 Wi-Fi 私有 IPv4 地址。请确认手机已连接 Wi-Fi，并与电脑处于同一局域网。");
            return host;
        }

        private static string AndroidWifiPort(string field)
        {
            ushort port;
            return UInt16.TryParse(field, NumberStyles.None, CultureInfo.InvariantCulture, out port) &&
                port != 0 && port.ToString(CultureInfo.InvariantCulture) == field ? field : null;
        }

        private static List<string> AndroidWifiCandidates(string host, string serial, string payload, string services)
        {
            var ports = new List<string>();
            string namePrefix = "adb-" + serial + "-";
            foreach (string line in services.Split('\n'))
            {
                string[] fields = line.Split((char[])null, StringSplitOptions.RemoveEmptyEntries);
                if (fields.Length < 3 || !fields[0].StartsWith(namePrefix, StringComparison.Ordinal) ||
                    fields[0].Length <= namePrefix.Length || fields[1].TrimEnd('.') != "_adb-tls-connect._tcp") continue;
                string[] pair = fields.Last().Split(':');
                if (pair.Length != 2 || pair[0] != host || AndroidWifiPort(pair[1]) == null) continue;
                // A pairing service is not a debug endpoint. Classic broadcasts
                // are not authoritative without a previously verified address.
                ports.Add(pair[1]);
                break;
            }
            string tls = null, tcp = null;
            foreach (string line in payload.Split('\n'))
            {
                if (line.StartsWith("XPIN_TLS=", StringComparison.Ordinal))
                    tls = AndroidWifiPort(line.Substring("XPIN_TLS=".Length).Trim());
                if (line.StartsWith("XPIN_PORT=", StringComparison.Ordinal))
                    tcp = AndroidWifiPort(line.Substring("XPIN_PORT=".Length).Trim());
            }
            if (tls != null) ports.Add(tls);
            ports.Add(tcp ?? "5555");
            return ports.Distinct().OrderBy(port => port == "5555").Select(port => host + ":" + port).ToList();
        }

        internal static void TestAndroidWifi()
        {
            const string ip = "192.168.1.20";
            const string info = "XPIN_PORT=5555\r\nXPIN_TLS=37123\r\n1: lo: <UP>\n inet 127.0.0.1/8\n" +
                "3: wlan0: <UP>\n inet 192.168.1.20/24 brd 192.168.1.255 scope global wlan0\n" +
                " inet6 fe80::1/64\n4: rmnet0: <UP>\n inet 10.1.1.1/24";
            const string mdns = "List of discovered mdns services\nadb-abc-test _adb-tls-pairing._tcp 192.168.1.20:31000\n" +
                "adb-abc2-test _adb-tls-connect._tcp 192.168.1.20:32000\n" +
                "adb-abc-test _adb-tls-connect._tcp 192.168.1.21:33000\n" +
                "adb-abc-test _adb._tcp 192.168.1.20:34000\nadb-abc-test _adb-tls-connect._tcp. 192.168.1.20:37123";
            if (AndroidWifiHost(info) != ip ||
                !AndroidWifiCandidates(ip, "abc", info, mdns).SequenceEqual(new[] { ip + ":37123", ip + ":5555" }) ||
                !AndroidWifiCandidates(ip, "abc", "XPIN_TLS=37234\nXPIN_PORT=5678", mdns)
                    .SequenceEqual(new[] { ip + ":37123", ip + ":37234", ip + ":5678" }) ||
                AndroidWifiCandidates(ip, "abc", "XPIN_TLS=65536\nXPIN_PORT=-1", "").Single() != ip + ":5555" ||
                AndroidWifiHost("inet 172.31.0.255/23") != "172.31.0.255" ||
                AndroidWifiHost("inet addr:10.0.0.12") != "10.0.0.12")
                throw new InvalidDataException("Android 无线调试候选地址解析失败。");
            foreach (string bad in new[] { "inet6 ::1", "inet 8.8.8.8/24", "inet 172.32.0.1/16",
                "inet 169.254.1.1/16", "inet 192.168.1.255/24", "inet 10.0.0.0/8", "inet 10.0.0.2/33",
                "inet 192.168.007.3/24", "inet 192.168.1.1/24\ninet 192.168.1.2/24", "2: tun0: <UP>\n inet 10.0.0.1/8" })
            {
                try { AndroidWifiHost(bad); }
                catch (IOException) { continue; }
                throw new InvalidDataException("无法核实的 Wi-Fi 地址被接受。");
            }
        }
    }
}
