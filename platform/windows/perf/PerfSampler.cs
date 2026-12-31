using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    sealed class PerfSampler : IBatchSampler
    {
        public static bool RecorderAvailable { get { return AndroidRecorder.Available; } }
        public string Status { get; private set; }
        private readonly Device device;
        private readonly FrameFeed frames;
        private AndroidRecorder recorder;
        private string fallback;
        private readonly DischargePower power = new DischargePower();
        private readonly CpuCounters cpu = new CpuCounters();
        private readonly object lifetime = new object();
        private CancellationTokenSource stop;
        private Thread reader;
        private bool disposed;

        public PerfSampler(Device device, string target, string layer = null, bool useRecorder = false)
        {
            if (!ValidPackage(target)) throw new ArgumentException("请先选择应用或填写有效包名。");
            if (!String.IsNullOrEmpty(layer) && (device.Platform != "Android" ||
                !FrameFeed.AndroidLayers(layer, target).Contains(layer)))
                throw new ArgumentException("请选择属于目标应用的有效 Android 图层。");
            // A reconnected transport may have a different selector. Keep it local
            // to this capture, with the original hardware identity pinned.
            this.device = new Device { Platform = device.Platform, Id = device.Id, Serial = device.Serial,
                Wireless = device.Wireless, Name = device.Name };
            frames = new FrameFeed(this.device, target, layer);
            if (device.Platform == "Android" && useRecorder)
            {
                if (RecorderAvailable) recorder = new AndroidRecorder(this.device, target, layer);
                else fallback = "此版本未内置设备缓存，已直接采样";
            }
        }

        public static List<string> Layers(Device device, string package, CancellationToken token)
        {
            if (device.Platform != "Android") return new List<string>();
            if (!ValidPackage(package)) throw new ArgumentException("请选择有效的应用包名。");
            return FrameFeed.AndroidLayers(Tools.Shell(device, "dumpsys SurfaceFlinger --list", token), package);
        }

        private static bool ValidPackage(string name)
        {
            return !String.IsNullOrEmpty(name) && name.Length <= 255 &&
                Regex.IsMatch(name, @"\A[A-Za-z][A-Za-z0-9_]*(?:\.[A-Za-z0-9_]+)*\z");
        }

        private static List<string> ParsePackages(string output, bool harmony)
        {
            var names = new SortedSet<string>(StringComparer.Ordinal);
            foreach (string raw in output.Split('\n'))
            {
                string name = raw.Trim();
                if (!harmony)
                {
                    if (!name.StartsWith("package:", StringComparison.Ordinal)) continue;
                    name = name.Substring(8).Trim();
                }
                else if (!name.Contains(".")) continue;
                if (ValidPackage(name)) names.Add(name);
            }
            return names.ToList();
        }

        public static List<string> Packages(Device device, CancellationToken token)
        {
            bool harmony = device.Platform == "Harmony";
            string result = Tools.Shell(device, harmony ? "bm dump -a" : "pm list packages", token, 10000);
            return ParsePackages(result, harmony);
        }

        private static string AndroidFront(string result)
        {
            foreach (string key in new[] { "topResumedActivity", "mResumedActivity", "ResumedActivity", "mCurrentFocus", "mFocusedApp" })
            {
                Match m = Regex.Match(result, @"\b" + key + @"\s*[:=][^\r\n]*?\bu\d+\s+([A-Za-z0-9_.]+)/");
                if (m.Success && ValidPackage(m.Groups[1].Value)) return m.Groups[1].Value;
            }
            return "";
        }

        private static string HarmonyFront(string output)
        {
            string name = "", found = "";
            bool page = false;
            foreach (string raw in output.Split('\n'))
            {
                string line = raw.Trim();
                if (line.StartsWith("AbilityRecord ") || line.StartsWith("Mission ID "))
                {
                    name = "";
                    page = false;
                }
                else if (line.StartsWith("bundle name ["))
                    name = Regex.Match(line, @"^bundle name \[([A-Za-z0-9_.]+)\]").Groups[1].Value;
                else if (line.StartsWith("ability type ")) page = line.Contains("[PAGE]");
                else if (page && ValidPackage(name) && Regex.IsMatch(line, @"^state\s+#FOREGROUND(\s|$)"))
                {
                    if (found.Length != 0 && found != name) throw new InvalidOperationException("多个应用处于前台，请手动选择。");
                    found = name;
                }
            }
            return found;
        }

        public static string Foreground(Device device, CancellationToken token)
        {
            if (device.Platform == "Harmony")
            {
                string name = HarmonyFront(Tools.Shell(device, "aa dump -a || true", token));
                return name.Length > 0 ? name : HarmonyFront(Tools.Shell(device, "hidumper -s AbilityManagerService -a '-a' || true", token));
            }
            const string command = "dumpsys activity activities 2>/dev/null | grep -E 'topResumedActivity|mResumedActivity|ResumedActivity:'; " +
                "dumpsys window 2>/dev/null | grep -E 'mCurrentFocus=|mFocusedApp='; true";
            return AndroidFront(Tools.Shell(device, command, token));
        }

        // The short SurfaceFlinger ring can roll over several times between two UI samples.
        // Keep a single cancellable frame reader, independent of slow battery service queries.
        private void StartReader(CancellationToken token)
        {
            lock (lifetime)
            {
                if (disposed) throw new ObjectDisposedException("PerfSampler");
                if (reader != null) return;
                stop = CancellationTokenSource.CreateLinkedTokenSource(token);
                reader = new Thread(() => frames.Run(stop.Token)) { IsBackground = true, Name = "XPin frame reader" };
                reader.Start();
            }
        }

        public IEnumerable<Sample> ReadBatch(CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            if (disposed) throw new ObjectDisposedException("PerfSampler");
            if (recorder != null)
            {
                try
                {
                    var samples = recorder.Read(token);
                    Status = recorder.Status;
                    return samples;
                }
                catch (OperationCanceledException) { throw; }
                catch (Exception ex)
                {
                    token.ThrowIfCancellationRequested();
                    fallback = "设备缓存不可用，已直接采样" + (ex is RecorderExpiredException ? "（缓存已过期）" : "");
                    recorder.Dispose();
                    recorder = null;
                }
            }
            Sample point = Read(token);
            if (fallback != null)
            {
                point.Note = String.IsNullOrEmpty(point.Note) ? fallback : fallback + " · " + point.Note;
                fallback = null;
            }
            Status = null;
            return new[] { point };
        }

        public Sample Read(CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            StartReader(token);
            bool harmony = device.Platform == "Harmony";
            string command = "head -n 1 /proc/stat 2>/dev/null; " +
                (harmony ? "hidumper -s 3302 -a '-i'" : DischargePower.AndroidCommand) + "; true";
            string raw = Tools.Shell(device, command, token);
            token.ThrowIfCancellationRequested();
            return Measurements(raw, harmony, frames, cpu, power, new List<string>());
        }

        internal static Sample Measurements(string raw, bool harmony, FrameFeed frames, CpuCounters cpu,
            DischargePower power, List<string> note)
        {
            Battery battery = harmony ? Battery.Harmony(raw) : Battery.Android(raw);
            var sample = new Sample {
                Battery = battery.Level, Temperature = battery.Temperature,
                Cpu = cpu.Read(raw), Power = power.Read(raw, harmony, battery)
            };
            frames.Take(sample, note);
            if (!sample.Cpu.HasValue && cpu.Missing) note.Add("无 CPU 计数");
            if (battery.External == true || battery.Charging == true) note.Add("外接供电，暂停功耗估算");
            else if (!sample.Power.HasValue) note.Add("无有效放电数据");
            sample.Note = String.Join(" · ", note);
            return sample;
        }

        public void Dispose()
        {
            lock (lifetime)
            {
                if (disposed) return;
                disposed = true;
                if (recorder != null) recorder.Dispose();
                if (stop == null) return;
                stop.Cancel();
                reader.Join();
                stop.Dispose();
            }
        }

        internal sealed class CpuCounters
        {
            private long[] previous;
            public bool Missing { get { return previous == null; } }

            public double? Read(string data)
            {
                long[] prior = previous;
                previous = null;
                string row = data.Split('\n').FirstOrDefault(l => Regex.IsMatch(l, @"^cpu\s"));
                if (row == null) return null;
                // Fields after steal are guest time, already included in user/nice.
                string[] parts = Regex.Split(row.Trim(), @"\s+").Skip(1).Take(8).ToArray();
                if (parts.Length < 5) return null;
                long[] current = new long[parts.Length];
                for (int i = 0; i < parts.Length; i++)
                    if (!Int64.TryParse(parts[i], NumberStyles.None, CultureInfo.InvariantCulture, out current[i])) return null;
                previous = current;
                if (prior == null || current.Length != prior.Length) return null;
                double total = 0, idle = 0;
                for (int i = 0; i < current.Length; i++)
                {
                    long delta = current[i] - prior[i];
                    if (delta < 0) return null;
                    total += delta;
                    if (i == 3 || i == 4) idle += delta;
                }
                if (total <= 0) return null;
                return 100 * (total - idle) / total;
            }
        }

        internal static void Check(bool ok, string test)
        {
            if (!ok) throw new InvalidOperationException("PerfSampler: " + test);
        }

        public static void SelfTest()
        {
            Check(!ValidPackage("abc\ntrue") && !ValidPackage("a;whoami") && !ValidPackage("a..b"), "package validation");
            Check(ParsePackages("noise\npackage:b.app\r\npackage:a.app\npackage:b.app", false)
                .SequenceEqual(new[] { "a.app", "b.app" }), "Android packages");
            Check(ParsePackages("ID: 100:\n\tcom.test.game\n", true).Single() == "com.test.game", "Harmony packages");
            Check(AndroidFront("mCurrentFocus=Window{0 u0 a.b/.App}\ntopResumedActivity=ActivityRecord{d u10 b.c/.Home}") == "b.c", "Android foreground");
            Check(HarmonyFront("bundle name [a.b]\nability type [PAGE]\nstate #FOREGROUNDING\nAbilityRecord ID #4\nbundle name [c.d]\nability type [PAGE]\nstate #FOREGROUND") == "c.d", "Harmony foreground");
            var load = new CpuCounters();
            Check(load.Read("cpu 10 0 20 35 5 0 0 0 2 0") == null &&
                  load.Read("cpu 30 0 30 95 15 0 0 0 20 0\nvoltage: 4000") == 30 &&
                  load.Read("cpu 10 0 5 10 0 0 0 0") == null && load.Read("cpu0 5 3 2 1 0") == null, "CPU deltas");
            FrameFeed.SelfTest();
            DischargePower.SelfTest();
            AndroidRecorder.SelfTest();
        }
    }
}
