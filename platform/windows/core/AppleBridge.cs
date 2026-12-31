using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    public static partial class Tools
    {
        // Keep every operation on a phone on the same usbmux transport. A
        // missing libimobiledevice CLI must not hide a working Apple service.
        static List<Device> AppleDevices(ScanStatus status, List<string> notices, CancellationToken token)
        {
            try
            {
                Find("idevice_id");
                Find("ideviceinfo");
                var usb = AppleTargets(false, Run("idevice_id", new[] { "-l" }, token)).ToList();
                status.AppleProvider = "libimobiledevice";
                try { usb.AddRange(AppleTargets(true, Run("idevice_id", new[] { "-n" }, token))); }
                catch (OperationCanceledException) { throw; }
                catch (Exception e) { notices.Add("iOS Wi-Fi · " + e.Message); }
                return usb;
            }
            catch (OperationCanceledException) { throw; }
            catch (FileNotFoundException) { }
            catch (Exception error) { notices.Add("iOS · libimobiledevice 不可用，尝试备用通道。" + error.Message); }

            status.AppleProvider = "pymobiledevice3";
            return BridgeTargets(token);
        }

        internal static string ApplePython()
        {
            string custom = (Environment.GetEnvironmentVariable("XPIN_IOS_PYTHON") ?? "").Trim().Trim('"');
            if (custom.Length > 0)
            {
                if (!Absolute(custom) || !File.Exists(custom))
                    throw new FileNotFoundException("XPIN_IOS_PYTHON 必须指向 python.exe 的完整路径。");
                return custom;
            }
            string app = AppDomain.CurrentDomain.BaseDirectory;
            foreach (string root in new[] { ToolDirectory, Path.Combine(app, "tools") })
            {
                if (!Absolute(root)) continue;
                string embedded = Path.Combine(root, @"ios\python.exe");
                if (File.Exists(embedded)) return embedded;
            }
            string venv = Path.Combine(app, @".venv-ios\Scripts\python.exe");
            if (File.Exists(venv)) return venv;
            foreach (string path in (Environment.GetEnvironmentVariable("PATH") ?? "").Split(';'))
            {
                string dir = path.Trim().Trim('"').TrimEnd('\\', '/');
                if (!Absolute(dir) || dir.EndsWith(@"\Microsoft\WindowsApps", StringComparison.OrdinalIgnoreCase))
                    continue;
                string exe = Path.Combine(dir, "python.exe");
                if (File.Exists(exe)) return exe;
            }
            throw new FileNotFoundException("缺少 iOS 运行环境。请完整解压便携包中的 tools\\ios，或参阅 IOS.md。");
        }

        internal static string[] AppleArguments(string action, Device device, string bundle = null)
        {
            string helper = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "IOSBridge.py");
            if (!File.Exists(helper)) throw new FileNotFoundException("请将 IOSBridge.py 放在程序同一目录。");
            var args = new List<string> { "-I", "-X", "utf8", "-B", "-u", helper, action };
            if (device != null)
            {
                if (device.Platform != "iOS" || device.Id != device.Serial ||
                    !Regex.IsMatch(device.Id ?? "", @"\A(?:[a-fA-F0-9]{40}|[a-fA-F0-9]{8}-[a-fA-F0-9]{16})\z"))
                    throw new ArgumentException("iOS 设备标识无效，请重新查找。");
                args.Add(device.Id);
                args.Add(device.Wireless ? "Network" : "USB");
                if (bundle != null) args.Add(bundle);
            }
            return args.ToArray();
        }

        internal static string AppleCommand(string action, Device device, string bundle)
        {
            return String.Join(" ", AppleArguments(action, device, bundle).Select(Quote));
        }

        [DataContract]
        sealed class AppleResponse
        {
            [DataMember] public string Error { get; set; }
            [DataMember] public bool Missing { get; set; }
            [DataMember] public string[] Usb { get; set; }
            [DataMember] public string[] Network { get; set; }
            [DataMember] public string Name { get; set; }
            [DataMember] public string Note { get; set; }
        }

        static AppleResponse AppleQuery(string action, Device device, CancellationToken token)
        {
            string output = Invoke(ApplePython(), AppleArguments(action, device), token, 8000, null);
            if (String.IsNullOrWhiteSpace(output) || output.Length > 1024 * 1024)
                throw new IOException("iOS 连接工具未返回有效数据，请检查 IOS.md 中的环境要求。");
            using (var buffer = new MemoryStream(Encoding.UTF8.GetBytes(output)))
            {
                var data = (AppleResponse)new DataContractJsonSerializer(typeof(AppleResponse)).ReadObject(buffer);
                if (data == null) throw new IOException("iOS 连接工具返回空数据。");
                if (data.Missing) throw new FileNotFoundException(data.Error);
                if (!String.IsNullOrEmpty(data.Error)) throw new IOException(data.Error);
                return data;
            }
        }

        static List<Device> BridgeTargets(CancellationToken token)
        {
            var reply = AppleQuery("devices", null, token);
            if (reply.Usb == null || reply.Network == null) throw new IOException("无法读取 iOS 设备列表。");
            var routes = AppleTargets(false, String.Join("\n", reply.Usb))
                .Concat(AppleTargets(true, String.Join("\n", reply.Network))).ToList();
            foreach (Device device in routes) device.AppleBridge = true;
            return routes;
        }

        static string AppleName(Device device, CancellationToken token, List<string> notices)
        {
            var info = AppleQuery(notices == null ? "info" : "status", device, token);
            if (String.IsNullOrWhiteSpace(info.Name)) throw new IOException("无法读取 iOS 设备名称，请解锁并信任电脑。");
            if (notices != null && !String.IsNullOrWhiteSpace(info.Note))
                notices.Add("iOS · " + info.Name + " · " + info.Note);
            return info.Name;
        }
    }
}
