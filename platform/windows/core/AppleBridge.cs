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
        // Keep the device bridge tied to this build. Do not search PATH or
        // tool directories for an executable that handles device data.
        internal static string AppleCollector()
        {
            string path = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "xpin-ios.exe");
            if (!File.Exists(path)) throw new FileNotFoundException("缺少 xpin-ios.exe，请完整解压 XPin 安装包。");
            return path;
        }

        static bool AppleId(string id)
        {
            return Regex.IsMatch(id ?? "", @"\A(?:[a-fA-F0-9]{40}|[a-fA-F0-9]{8}-[a-fA-F0-9]{16})\z");
        }

        internal static string[] AppleArguments(string action, Device device, string bundle = null)
        {
            var args = new List<string> { "--ipc", action };
            if (device != null)
            {
                if (device.Platform != "iOS" || device.Id != device.Serial || !AppleId(device.Id))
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
        sealed class ApplePhone
        {
            [DataMember] public string Serial { get; set; }
            [DataMember] public string Name { get; set; }
            [DataMember] public bool Usb { get; set; }
            [DataMember] public bool Wifi { get; set; }
        }

        [DataContract]
        sealed class AppleResponse
        {
            [DataMember] public string Error { get; set; }
            [DataMember] public bool Ready { get; set; }
            [DataMember] public ApplePhone[] Phones { get; set; }
            [DataMember] public string[] Notices { get; set; }
            [DataMember] public string Name { get; set; }
            [DataMember] public string Serial { get; set; }
        }

        static AppleResponse AppleQuery(string action, Device device, CancellationToken token)
        {
            string output = Invoke(AppleCollector(), AppleArguments(action, device), token,
                action == "prepare" ? 130000 : (action == "scan" ? 30000 : 17000), null);
            if (String.IsNullOrWhiteSpace(output) || output.Length > 1024 * 1024)
                throw new IOException("iOS 连接工具未返回有效数据，请检查 IOS.md 中的环境要求。");
            using (var buffer = new MemoryStream(Encoding.UTF8.GetBytes(output)))
            {
                var data = (AppleResponse)new DataContractJsonSerializer(typeof(AppleResponse)).ReadObject(buffer);
                if (data == null) throw new IOException("iOS 连接工具返回空数据。");
                if (!String.IsNullOrEmpty(data.Error)) throw new IOException(data.Error);
                return data;
            }
        }

        static List<Device> ScanApple(CancellationToken token, List<string> notices)
        {
            var reply = AppleQuery("scan", null, token);
            if (reply.Phones == null || reply.Notices == null) throw new IOException("无法读取 iOS 设备列表。");
            var result = new List<Device>();
            foreach (var phone in reply.Phones)
            {
                if (phone == null || !AppleId(phone.Serial) || String.IsNullOrWhiteSpace(phone.Name) ||
                    phone.Name.Any(Char.IsControl) || (!phone.Usb && !phone.Wifi))
                    throw new IOException("iOS 设备信息无效，请重新查找。");
                foreach (bool wifi in new[] { false, true })
                    if (wifi ? phone.Wifi : phone.Usb)
                        result.Add(new Device { Platform = "iOS", Id = phone.Serial, Serial = phone.Serial,
                            Name = phone.Name, Wireless = wifi });
            }
            notices.AddRange(reply.Notices.Where(n => !String.IsNullOrWhiteSpace(n)));
            return result;
        }

        internal static void PrepareApple(Device device, CancellationToken token)
        {
            if (!AppleQuery("prepare", device, token).Ready) throw new IOException("开发者映像准备失败。");
        }

        static string AppleName(Device device, CancellationToken token)
        {
            var info = AppleQuery("info", device, token);
            if (String.IsNullOrWhiteSpace(info.Name)) throw new IOException("无法读取 iOS 设备名称，请解锁并信任电脑。");
            return info.Name;
        }

        static Device AppleWifi(Device source, CancellationToken token)
        {
            var info = AppleQuery("wifi", source, token);
            if (source.Serial != info.Serial || String.IsNullOrWhiteSpace(info.Name))
                throw new IOException("iOS 无线设备身份不符，请重新查找。");
            return new Device { Platform = "iOS", Id = source.Id, Serial = source.Serial, Name = info.Name, Wireless = true };
        }
    }
}
