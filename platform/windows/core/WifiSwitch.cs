using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    // A consent prompt is bound to one USB transport and one observed set of
    // ports. It cannot be applied to another phone, address or second attempt.
    internal sealed class WifiResult
    {
        internal readonly Device Wireless;
        internal readonly string Address;
        readonly string platform, id, serial, transport, candidates;
        int used;

        internal WifiResult(Device verified)
        {
            Wireless = verified;
            Address = verified.Id;
        }

        internal WifiResult(Device source, List<string> endpoints)
        {
            platform = source.Platform;
            id = source.Id;
            serial = source.Serial;
            transport = source.Transport;
            candidates = String.Join(",", endpoints);
            Address = endpoints.Last();
        }

        internal void Consume(Device source, List<string> endpoints)
        {
            if (Interlocked.Exchange(ref used, 1) != 0 || Wireless != null || source.Id != id ||
                source.Serial != serial || source.Platform != platform || source.Transport != transport ||
                candidates != String.Join(",", endpoints))
                throw new IOException("确认期间设备、USB 连接或 Wi-Fi 地址发生变化，请重新查找后再试。");
        }
    }

    public static partial class Tools
    {
        sealed class PortClosed : IOException
        {
            internal PortClosed() : base("设备未接受无线连接，请检查无线调试端口或通过 USB 选择「转无线」。") {}
        }

        static bool PortRefused(bool adb, string reply)
        {
            if (Regex.IsMatch(reply, @"(?i)auth|permission|授权|access denied|权限")) return false;
            return Regex.IsMatch(reply, @"(?i)connection refused|actively refused|积极拒绝|拒绝连接|\b10061\b") ||
                (!adb && Regex.IsMatch(reply, @"(?i)connect failed"));
        }

        // Both clients may sample the same phone. Only a port change needs
        // exclusive access. Windows closes the handles even after a crash.
        internal static IDisposable HoldTransport(Device phone, bool exclusive)
        {
            if (phone.Platform == "iOS" || String.IsNullOrEmpty(phone.Serial)) return null;
            string file;
            using (var hash = SHA256.Create())
                file = BitConverter.ToString(hash.ComputeHash(Encoding.UTF8.GetBytes(phone.Platform + ":" + phone.Serial)));
            try
            {
                return new FileStream(Path.Combine(Path.GetTempPath(), "XPin-" + file + ".lock"),
                    FileMode.OpenOrCreate, FileAccess.ReadWrite, exclusive ? FileShare.None : FileShare.ReadWrite | FileShare.Delete,
                    4096, FileOptions.DeleteOnClose);
            }
            catch (IOException ex)
            {
                throw new IOException("此手机正在其他 XPin 窗口测试或切换调试端口，请稍后再试。", ex);
            }
        }

        internal static Device CheckedRoute(Device route, string serial, CancellationToken token)
        {
            if (route.Serial != serial || !ValidId(serial)) throw new IOException("设备身份已变化，请重新查找。");
            var candidate = new Device { Id = route.Id, Platform = route.Platform, Name = route.Name,
                Serial = serial, Wireless = route.Wireless, Transport = route.Transport, AppleBridge = route.AppleBridge };
            Describe(candidate, token);
            return candidate;
        }

        static Device AppleWifi(Device source, CancellationToken token)
        {
            var routes = source.AppleBridge ? BridgeTargets(token) : null;
            if (source.Id != source.Serial ||
                !(routes == null ? AppleTargets(false, Run("idevice_id", new[] { "-l" }, token)) :
                    routes.Where(d => !d.Wireless)).Any(d => d.Id == source.Id))
                throw new IOException("未找到原来的 iPhone 或 iPad，请连接 USB 并信任这台电脑。");
            var wifi = (routes == null ? AppleTargets(true, Run("idevice_id", new[] { "-n" }, token)) :
                routes.Where(d => d.Wireless)).FirstOrDefault(d => d.Id == source.Id);
            if (wifi == null)
                throw new IOException("请在 Windows 的 Apple 设备或 iTunes 中启用这台设备的 Wi-Fi 同步，保持同一局域网后重试。");
            Describe(wifi, token);
            return wifi;
        }

        static Device CheckUsb(Device source, CancellationToken token, out List<Device> routes, out string listing)
        {
            listing = source.Platform == "Android" ? Run("adb", new[] { "devices", "-l" }, token) :
                                                    Run("hdc", new[] { "list", "targets", "-v" }, token);
            routes = Targets(source.Platform, listing, new List<string>());
            var usb = routes.SingleOrDefault(d => !d.Wireless && d.Id == source.Id);
            if (usb == null || (source.Transport != null && source.Transport != usb.Transport))
                throw new IOException("USB 连接已变化，请重新查找设备并确认手机已授权。");
            usb.Serial = source.Serial;
            return usb;
        }

        // Reuse a live route only after reading its hardware ID. Never detach
        // a shared connection when verification fails.
        static Device ReuseWifi(Device usb, List<Device> routes, string saved, CancellationToken token)
        {
            foreach (var wifi in routes.Where(d => d.Wireless).OrderByDescending(d => d.Id == saved))
            {
                token.ThrowIfCancellationRequested();
                try { Describe(wifi, token); }
                catch (IOException) { continue; }
                catch (TimeoutException) { continue; }
                if (wifi.Serial != usb.Serial) continue;
                Describe(usb, token);
                return wifi;
            }
            return null;
        }

        static List<string> WifiCandidates(Device usb, string saved, CancellationToken token)
        {
            var endpoints = usb.Platform == "Android" ? AndroidEndpoints(usb, token) : HarmonyEndpoints(usb, token);
            if (endpoints.Count == 0) throw new IOException("未读取到手机的 Wi-Fi 地址。");
            if (!String.IsNullOrEmpty(saved))
            {
                // The stored port may still be valid after DHCP changes the IP.
                // Always use the phone's current host, never the stale one.
                try
                {
                    string host = endpoints[0].Split(':')[0];
                    string candidate = host + ":" + Endpoint(saved).Split(':')[1];
                    int index = endpoints.IndexOf(host + ":5555");
                    if (index >= 0 && !endpoints.Contains(candidate)) endpoints.Insert(index, candidate);
                }
                catch (ArgumentException) { }
            }
            return endpoints;
        }

        static void CheckHost(string listing, string address)
        {
            string host = address.Split(':')[0];
            foreach (string row in listing.Split('\n'))
            {
                var words = Regex.Split(row.Trim(), @"\s+");
                if (words.Length < 2 || !words[0].StartsWith(host + ":", StringComparison.Ordinal)) continue;
                if (words.Any(s => s.Equals("offline", StringComparison.OrdinalIgnoreCase))) continue;
                throw new IOException("此 Wi-Fi 地址有其他调试通道或尚未授权。请检查设备身份并在手机上允许调试后重试。");
            }
        }

        // Only this explicit UI action may request a port change. Discovery,
        // manual connections, history and background retries never enter it.
        internal static WifiResult SwitchToWifi(Device source, string savedEndpoint, WifiResult confirmation, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            if (source == null || source.Wireless || !ValidId(source.Id) || !ValidId(source.Serial))
                throw new IOException("请先连接 USB 并在手机上允许调试。");
            if (source.Platform == "iOS") return new WifiResult(AppleWifi(source, token));
            bool adb = source.Platform == "Android";
            if (!adb && source.Platform != "Harmony") throw new IOException("暂不支持此设备。");

            List<Device> routes;
            string listing;
            var usb = CheckUsb(source, token, out routes, out listing);
            var live = ReuseWifi(usb, routes, savedEndpoint, token);
            if (live != null) return new WifiResult(live);
            var endpoints = WifiCandidates(usb, savedEndpoint, token);
            if (confirmation != null) confirmation.Consume(usb, endpoints);
            string address = endpoints.Last();
            CheckHost(listing, address);
            foreach (var endpoint in endpoints)
            {
                try { return new WifiResult(OpenWireless(usb.Platform, endpoint, usb.Serial, token)); }
                catch (PortClosed) { }
            }
            if (!address.EndsWith(":5555", StringComparison.Ordinal))
                throw new IOException("手机报告的调试端口未接受连接，请在手机上检查无线调试地址。");
            if (adb && usb.Transport == null)
                throw new IOException("无法核对 USB transport_id，请更新 Android Platform-Tools，或用「无线连接」手动配对。");

            using (HoldTransport(usb, true))
            {
                // The phone might have been unplugged, or a second application
                // may have connected it while the dialog was open.
                var now = CheckUsb(usb, token, out routes, out listing);
                live = ReuseWifi(now, routes, savedEndpoint, token);
                if (live != null) return new WifiResult(live);
                CheckHost(listing, address);
                if (confirmation == null) return new WifiResult(usb, endpoints);
                if (!WifiCandidates(now, savedEndpoint, token).SequenceEqual(endpoints))
                    throw new IOException("手机 Wi-Fi 地址或调试端口已变化，请重新查找设备。");
                token.ThrowIfCancellationRequested();
                // A restart can close the connection before its acknowledgement.
                // Send it exactly once, then check only the resulting Wi-Fi link.
                try
                {
                    if (adb) Run("adb", new[] { "-t", now.Transport, "tcpip", "5555" }, token, 10000);
                    else Run("hdc", new[] { "-t", now.Id, "tmode", "port", "5555" }, token, 10000);
                }
                catch (IOException) { }
                catch (TimeoutException) { }
                for (int attempt = 0; attempt < (adb ? 5 : 3); attempt++)
                {
                    if (token.WaitHandle.WaitOne(800)) token.ThrowIfCancellationRequested();
                    try { return new WifiResult(OpenWireless(usb.Platform, address, usb.Serial, token)); }
                    catch (PortClosed) { }
                }
            }
            throw new IOException("未能验证 " + address + "。请保留 USB 线，检查手机无线调试及授权状态后重试。");
        }
    }
}
