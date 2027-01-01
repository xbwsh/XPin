using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace XPin
{
    // All changes to the registry and session lifetimes run on the command thread.
    sealed class CaptureHost : IDisposable
    {
        readonly CancellationToken shutdown;
        readonly Dictionary<string, string> keys = new Dictionary<string, string>();
        readonly Dictionary<string, List<Device>> phones = new Dictionary<string, List<Device>>();
        readonly Dictionary<long, Session> sessions = new Dictionary<long, Session>();
        readonly Dictionary<string, string> meters = new Dictionary<string, string>();
        readonly ThermalStream camera;
        Task preparation;
        string preparationKey;
        WifiResult pending;
        string consent, consentKey;
        DateTime expires;

        public CaptureHost(CancellationToken token)
        {
            shutdown = token;
            camera = new ThermalStream(token);
        }

        string Key(Device d)
        {
            string identity = d.Platform + "/" + d.Serial;
            string key;
            if (!keys.TryGetValue(identity, out key)) keys[identity] = key = Guid.NewGuid().ToString("N");
            return key;
        }

        void Scan(Request r, Device connected = null)
        {
            var notices = new List<string>();
            var status = new ScanStatus();
            var found = Tools.Discover(true, notices, shutdown, status);
            string preferred = "";
            string message = "";
            if (connected != null)
            {
                // A manual connection is verified before discovery. Some transports
                // appear in the CLI list later than the first successful response.
                preferred = Key(connected);
                if (!found.Any(d => d.Wireless && Key(d) == preferred)) found.Add(connected);
                message = "已连接 " + connected.Name;
                if (sessions.Values.Any(s => s.Start.key == preferred))
                {
                    preferred = "";
                    message += "，正在进行的测试保留原连接";
                }
            }
            phones.Clear();
            pending = null;
            foreach (var group in found.GroupBy(Key))
                phones.Add(group.Key, group.OrderBy(d => d.Wireless).ToList());
            Program.Send(r, "devices", new {
                preferred, phones = phones.Select(p => new {
                    key = p.Key, platform = p.Value[0].Platform, name = p.Value[0].Name,
                    usb = p.Value.Any(d => !d.Wireless), wifi = p.Value.Any(d => d.Wireless)
                }).ToArray(), notices, recorder = PerfSampler.RecorderAvailable,
                adb = status.Adb, adb_bundled = status.AdbBundled, hdc = status.Hdc, apple = status.Apple,
                apple_provider = status.AppleProvider, failed = status.Failed
            }, message);
        }

        Device Route(Request r)
        {
            List<Device> candidates;
            if (String.IsNullOrEmpty(r.key) || !phones.TryGetValue(r.key, out candidates))
                throw new IOException("请重新查找并选择设备。");
            var phone = candidates.FirstOrDefault(d => d.Wireless == r.wireless);
            if (phone == null) throw new IOException("所选连接不可用，请重新查找设备。");
            return phone;
        }

        void ChangeRoute(Request r, Device phone)
        {
            if (sessions.Values.Any(s => s.Start.key == r.key))
                throw new IOException("请先结束此设备上的性能与充电测试，再切换连接。");
            Device target;
            if (r.op == "usb")
            {
                var usb = phones[r.key].FirstOrDefault(d => !d.Wireless);
                if (usb == null) throw new IOException("请接入 USB 并重新查找设备。");
                target = Tools.CheckedRoute(usb, usb.Serial, shutdown);
            }
            else
            {
                WifiResult confirmation = null;
                if (!String.IsNullOrEmpty(r.confirmation))
                {
                    if (pending == null || consentKey != r.key || consent != r.confirmation || DateTime.UtcNow > expires)
                        throw new IOException("确认已失效，请重新选择转无线。");
                    confirmation = pending;
                }
                pending = null;
                var result = Tools.SwitchToWifi(phone, null, confirmation, shutdown);
                if (result.Wireless == null)
                {
                    pending = result;
                    consentKey = r.key;
                    consent = Guid.NewGuid().ToString("N");
                    expires = DateTime.UtcNow.AddMinutes(2);
                    Program.Send(r, "confirm", new { address = pending.Address, confirmation = consent });
                    return;
                }
                target = result.Wireless;
            }
            if (Key(target) != r.key) throw new IOException("设备身份已发生变化。");
            phones[r.key].RemoveAll(d => d.Wireless == target.Wireless);
            phones[r.key].Insert(0, target);
            Program.Send(r, "route", new { wireless = target.Wireless });
        }

        void Start(Request r, Device route)
        {
            if (r.mode != "perf" && r.mode != "charge") throw new ArgumentException("请选择测试类型。");
            if (sessions.Values.Any(s => s.Start.key == r.key && s.Start.mode == r.mode))
                throw new IOException("设备已在采集中。");
            if (r.mode == "charge" && !String.IsNullOrEmpty(r.meter))
            {
                string path;
                if (!meters.TryGetValue(r.meter, out path) || !ChargeSampler.Meters().ContainsKey(path))
                    throw new IOException("功率计已断开，请更新列表后重新绑定。");
                if (sessions.Values.Any(s => s.Start.meter == path))
                    throw new IOException("此功率计正在为其他设备采集。");
                r.meter = path;
            }
            else r.meter = null;
            var phone = Tools.CheckedRoute(route, route.Serial, shutdown);
            var session = new Session(r, phone);
            try { session.Resume(r, shutdown); }
            catch { session.Dispose(); throw; }
            sessions.Add(r.id, session);
        }

        void Control(Request r)
        {
            Session s;
            if (!sessions.TryGetValue(r.run, out s) || s.Start.key != r.key || s.Start.mode != r.mode)
                throw new IOException("对应的采集已结束。");
            if (r.op == "resume")
            {
                Tools.CheckedRoute(s.Phone, s.Phone.Serial, shutdown);
                s.Resume(r, shutdown);
                return;
            }
            s.Pause();
            if (r.op == "stop")
            {
                sessions.Remove(r.run);
                s.Dispose();
            }
            Program.Send(r, r.op == "stop" ? "stopped" : "paused", new { run = r.run });
        }

        void ListMeters(Request r)
        {
            var list = ChargeSampler.Meters();
            var found = new List<object>();
            foreach (var pair in list)
            {
                var key = meters.FirstOrDefault(p => p.Value == pair.Key).Key;
                if (key == null) meters[key = Guid.NewGuid().ToString("N")] = pair.Key;
                found.Add(new { key, name = pair.Value });
            }
            foreach (var old in meters.Where(p => !list.ContainsKey(p.Value)).ToList()) meters.Remove(old.Key);
            Program.Send(r, "meters", found);
        }

        public void Handle(Request r)
        {
            foreach (var finished in sessions.Where(p => p.Value.Failed).ToList())
            {
                sessions.Remove(finished.Key);
                finished.Value.Dispose();
            }
            switch (r.op)
            {
                case "scan": Scan(r); return;
                case "connect": Scan(r, Tools.OpenWireless(r.platform, r.address, null, shutdown)); return;
                case "pair": Program.Send(r, "paired", null, Tools.Pair(r.address, r.code, shutdown)); return;
                case "meters": ListMeters(r); return;
                case "thermal": camera.Start(r); return;
                case "thermal_stop": camera.Stop(); Program.Send(r, "thermal_stopped"); return;
                case "pause": case "resume": case "stop": Control(r); return;
            }
            var phone = Route(r);
            if (preparation != null && !preparation.IsCompleted &&
                (r.key == preparationKey || r.op == "prepare_ios"))
                throw new IOException("开发者映像正在准备中，请稍候。");
            switch (r.op)
            {
                case "wifi": case "usb": ChangeRoute(r, phone); break;
                case "prepare_ios":
                    if (phone.Platform != "iOS" || sessions.Values.Any(s => s.Start.key == r.key))
                        throw new IOException("请先结束这台 iOS 设备上的测试。");
                    // Downloads must not delay stop/pause on any other device.
                    preparationKey = r.key;
                    preparation = Task.Run(() =>
                    {
                        try
                        {
                            Tools.PrepareApple(phone, shutdown);
                            Program.Send(r, "ios_ready", null, "开发者映像已就绪，可以开始性能采集。");
                        }
                        catch (Exception ex) { Program.Send(r, "error", null, ex.GetBaseException().Message); }
                    });
                    break;
                case "apps":
                    Program.Send(r, "apps", phone.Platform == "iOS"
                        ? IOSPerf.Targets(phone, true, shutdown) : PerfSampler.Packages(phone, shutdown));
                    break;
                case "foreground":
                    if (phone.Platform == "iOS") throw new IOException("iOS 请从应用列表选择或填写应用标识。");
                    var app = PerfSampler.Foreground(phone, shutdown);
                    if (String.IsNullOrEmpty(app)) throw new IOException("未识别到前台应用，请打开目标应用或手动选择。");
                    Program.Send(r, "foreground", app);
                    break;
                case "layers": Program.Send(r, "layers", PerfSampler.Layers(phone, r.target, shutdown)); break;
                case "graphics":
                    phone.Layer = r.layer;
                    Program.Send(r, "graphics", GraphicsProbe.Inspect(phone, r.target, shutdown));
                    break;
                case "start": Start(r, phone); break;
                default: throw new ArgumentException("不支持的操作。");
            }
        }

        public void Dispose()
        {
            foreach (var session in sessions.Values) session.Interrupt();
            if (preparation != null) preparation.Wait(1500);
            camera.Stop();
            foreach (var session in sessions.Values)
            {
                try { session.Dispose(); }
                catch (IOException) { }
            }
        }
    }
}
