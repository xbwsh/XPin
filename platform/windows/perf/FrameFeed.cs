using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    // One writer polls a small rolling device buffer. Only completed intervals cross
    // the lock into the UI sampling thread. The device clock supplies all timestamps.
    internal sealed class FrameFeed
    {
        private readonly Device device;
        private readonly string package;
        private readonly string manual;
        private readonly Stopwatch clock = Stopwatch.StartNew();
        private readonly List<double> intervals = new List<double>();
        private string layer;
        private long previous, nextSearch;
        private bool observed, gap;
        private string status = "等待画面图层";
        private bool byName;

        public FrameFeed(Device device, string package, string manual = null)
        {
            this.device = device;
            this.package = package;
            this.manual = manual;
        }

        // All layer names are untrusted device output. Quote for the remote POSIX shell.
        internal static string Quote(string name)
        {
            return "'" + name.Replace("'", "'\\''") + "'";
        }

        private static bool SafeName(string name)
        {
            return name.Length > 0 && name.Length <= 512 && !name.Any(Char.IsControl);
        }

        internal static List<string> AndroidLayers(string listing, string target)
        {
            var owner = new Regex(@"(?<![a-zA-Z0-9_.])" + Regex.Escape(target) + @"(?![a-zA-Z0-9_.])");
            var names = new List<string>();
            foreach (string row in listing.Split('\n'))
            {
                string name = row.Trim();
                Match m = Regex.Match(name, @"^RequestedLayerState\{(.+?#[0-9]+)(?=\s|\})");
                if (m.Success) name = m.Groups[1].Value;
                if (!SafeName(name) || !owner.IsMatch(name)) continue;
                if (name.StartsWith("Background for ") || name.StartsWith("Bounds for ") ||
                    name.StartsWith("ActivityRecord") || name.Contains("InputSink")) continue;
                names.Add(name);
            }
            names.Reverse();
            return names.Distinct().OrderByDescending(n => n.Contains("SurfaceView") ? 2 :
                n.Contains(target + "/") ? 1 : 0).ToList();
        }

        // SurfaceFlinger reports desired-present, actual-present, ready. The first
        // line (refresh period) and INT64_MAX (pending present fence) are not frames.
        private static long[] AndroidTimes(string output)
        {
            var points = new SortedSet<long>();
            foreach (string row in output.Split('\n'))
            {
                string[] fields = row.Split((char[])null, StringSplitOptions.RemoveEmptyEntries);
                long time, unused;
                if (fields.Length == 3 && Int64.TryParse(fields[0], out unused) &&
                    Int64.TryParse(fields[1], out time) && Int64.TryParse(fields[2], out unused) &&
                    time > 0 && time < Int64.MaxValue) points.Add(time);
            }
            return points.ToArray();
        }

        private int AndroidPoll(CancellationToken token)
        {
            var names = new List<string>();
            if (!String.IsNullOrEmpty(manual)) names.Add(manual);
            else if (clock.ElapsedMilliseconds >= nextSearch)
            {
                names = AndroidLayers(Tools.Shell(device, "dumpsys SurfaceFlinger --list", token, 3000), package).Take(6).ToList();
                nextSearch = clock.ElapsedMilliseconds + (names.Count == 0 ? 1500 : 4000);
            }
            else if (layer != null) names.Add(layer);
            if (names.Count == 0)
            {
                Unavailable("请将目标应用切到前台");
                return 500;
            }

            // Batch the candidate queries into a single ADB round trip on re-discovery.
            string command = String.Join("; echo; echo XPIN_NEXT; ",
                names.Select(name => "dumpsys SurfaceFlinger --latency " + Quote(name)));
            string data = Tools.Shell(device, command + "; true", token, 3000);
            string[] sections = data.Split(new[] { "XPIN_NEXT" }, StringSplitOptions.None);
            var candidates = sections.Select(AndroidTimes).ToList();
            long latest = candidates.Max(t => t.LastOrDefault());
            int best = candidates.FindIndex(t => t.Length > 0 && latest - t.Last() <= 250000000);
            if (best < 0 || sections.Length != names.Count)
            {
                Unavailable("图层无可读呈现帧");
                nextSearch = clock.ElapsedMilliseconds + 750;
                return 500;
            }
            long[] times = candidates[best];
            Add(names[best], times, false);
            long span = times.Length >= 100 ? times.Last() - times[0] : 0;
            return span >= 1500000000 ? 500 : span >= 700000000 ? 250 : 200;
        }

        private sealed class Surface
        {
            public ulong Node;
            public string Name;
            public bool Unique;
            public string Key { get { return Node.ToString(CultureInfo.InvariantCulture) + "/" + Name; } }
            public string Query(bool useName)
            {
                string request = useName ? "fps " + Name : "fps -id " + Node.ToString(CultureInfo.InvariantCulture);
                return "hidumper -s 10 -a " + Quote(request) + "; true";
            }
        }

        private static List<Surface> HarmonySurfaces(string output)
        {
            var pids = new HashSet<ulong>();
            var surfaces = new Dictionary<ulong, Surface>();
            bool pidLine = false;
            foreach (string row in output.Split('\n'))
            {
                string line = row.Trim();
                if (pidLine)
                {
                    foreach (string field in line.Split((char[])null, StringSplitOptions.RemoveEmptyEntries))
                    {
                        uint pid;
                        if (UInt32.TryParse(field, out pid) && pid > 0) pids.Add(pid);
                    }
                    pidLine = false;
                }
                if (line == "XPIN_PID") pidLine = true;
                Match m = Regex.Match(line, @"^surface \[(.+)\] NodeId\[(\d+)\]");
                ulong node;
                if (!m.Success || !UInt64.TryParse(m.Groups[2].Value, out node)) continue;
                string name = m.Groups[1].Value;
                if (SafeName(name)) surfaces[node] = new Surface { Node = node, Name = name };
            }
            // RenderService encodes the owner PID in the high 32 bits. Same-name
            // surfaces from other PIDs prohibit the legacy name-only fallback.
            var owned = surfaces.Values.Where(s => pids.Contains(s.Node >> 32)).ToList();
            foreach (Surface s in owned) s.Unique = surfaces.Values.Count(other => other.Name == s.Name) == 1;
            return owned;
        }

        private static long[] HarmonyTimes(string output, string name)
        {
            var points = new SortedSet<long>();
            bool seen = false, matching = false;
            foreach (string row in output.Split('\n'))
            {
                string line = row.Trim();
                if (line.StartsWith("surface ["))
                {
                    matching = line == "surface [" + name + "]:";
                    if (matching && seen) return new long[0];
                    if (matching) seen = true;
                    continue;
                }
                if (!matching) continue;
                string[] parts = line.Split(':');
                long time, submit;
                if (parts.Length <= 2 && Int64.TryParse(parts[0], out submit) &&
                    Int64.TryParse(parts.Last(), out time) && time > 0 && time < Int64.MaxValue) points.Add(time);
            }
            return points.ToArray();
        }

        private Surface cached;
        private int HarmonyPoll(CancellationToken token)
        {
            string command = "echo XPIN_PID; pidof " + package + "; echo; hidumper -s 10 -a surface; echo";
            if (cached != null) command += "; echo XPIN_FRAMES; " + cached.Query(byName);
            string[] reply = Tools.Shell(device, command, token, 3000)
                .Split(new[] { "XPIN_FRAMES" }, StringSplitOptions.None);
            List<Surface> current = HarmonySurfaces(reply[0]);
            Surface best = null;
            bool named = false;
            long[] times = new long[0];
            foreach (Surface s in current.OrderByDescending(s => s.Key == layer).Take(4))
            {
                bool reuse = reply.Length == 2 && s.Key == layer && (!byName || s.Unique);
                bool useName = reuse && byName;
                string data = reuse ? reply[1] : Tools.Shell(device, s.Query(false), token, 3000);
                long[] points = HarmonyTimes(data, s.Name);
                if (points.Length == 0 && !useName && s.Unique)
                {
                    useName = true;
                    points = HarmonyTimes(Tools.Shell(device, s.Query(true), token, 3000), s.Name);
                }
                if (points.Length == 0 || points.Last() <= times.LastOrDefault()) continue;
                best = s;
                named = useName;
                times = points;
                if (reuse && points.Last() > previous && clock.ElapsedMilliseconds < nextSearch) break;
            }
            cached = best;
            if (best == null)
            {
                Unavailable("未找到目标应用的可读画面");
                return 1000;
            }
            if (clock.ElapsedMilliseconds >= nextSearch) nextSearch = clock.ElapsedMilliseconds + 4000;
            byName = named;
            Add(best.Key, times, true);
            return 500;
        }

        private void Unavailable(string reason)
        {
            lock (intervals)
            {
                status = reason;
                layer = null;
                cached = null;
                observed = false;
            }
        }

        internal void Add(string source, long[] times, bool harmony)
        {
            lock (intervals)
            {
                long latest = times.Last();
                if (layer != source || latest < previous)
                {
                    // The initial window predates this session. Keep only its endpoint.
                    layer = source;
                    previous = latest;
                    observed = false;
                    status = "正在建立帧基线";
                    return;
                }
                observed = true;
                if (latest == previous) return;
                int index = Array.BinarySearch(times, previous);
                // Only an exact overlap proves continuity. Still retain adjacent
                // intervals within a rolled-over suffix, never the missing gap.
                if (index < 0) { gap = true; index = ~index; }
                for (int i = index + 1; i < times.Length; i++)
                {
                    long delta = times[i] - times[i - 1];
                    if (harmony && delta > 3000000000L) { gap = true; continue; }
                    intervals.Add(delta / 1e6);
                }
                previous = latest;
            }
        }

        public void Take(Sample sample, List<string> notes)
        {
            lock (intervals)
            {
                sample.Layer = layer;
                sample.FrameMs = intervals.ToArray();
                if (intervals.Count > 0) sample.Fps = 1000.0 * intervals.Count / intervals.Sum();
                else if (observed && !gap) sample.Fps = 0;
                else if (!gap) notes.Add(status);
                if (gap) notes.Add("帧窗口不连续");
                intervals.Clear();
                gap = observed = false;
                if (layer != null) status = "等待新的画面数据";
            }
        }

        public void Run(CancellationToken token)
        {
            while (!token.IsCancellationRequested)
            {
                long started = clock.ElapsedMilliseconds;
                int delay;
                try { delay = device.Platform == "Harmony" ? HarmonyPoll(token) : AndroidPoll(token); }
                catch (OperationCanceledException) { return; }
                catch (Exception e)
                {
                    Unavailable(e is TimeoutException ? "图层查询超时" : "图层查询失败");
                    nextSearch = 0;
                    delay = 1000;
                }
                int remaining = (int)Math.Max(20L, started + delay - clock.ElapsedMilliseconds);
                if (token.WaitHandle.WaitOne(remaining)) return;
            }
        }

        public static void SelfTest()
        {
            var layers = AndroidLayers("org.app.test/.Main\norg.app/.Main\nRequestedLayerState{SurfaceView[org.app/.Main](BLAST)#15 x}\nother.org.app", "org.app");
            PerfSampler.Check(layers.Count == 2 && layers[0] == "SurfaceView[org.app/.Main](BLAST)#15" &&
                Quote("a'b") == "'a'\\''b'", "Android layer ownership and quoting");
            long[] points = AndroidTimes("16666666\n0 0 0\n1 22 2\n1 21 3\n1 22 3\n2 9223372036854775807 1\ntext 55 x");
            PerfSampler.Check(points.SequenceEqual(new long[] { 21, 22 }), "SurfaceFlinger present timestamps");
            var surfaces = HarmonySurfaces("XPIN_PID\n2\nsurface [App] NodeId[4294967297]\nsurface [App] NodeId[8589934593]");
            PerfSampler.Check(surfaces.Single().Node == 8589934593UL && !surfaces[0].Unique, "RenderService PID and names");
            string dump = "surface [Other]:\n44:45\nsurface [App]:\n33:42\n34:42\n25\n0:0";
            PerfSampler.Check(HarmonyTimes(dump, "App").SequenceEqual(new long[] { 25, 42 }) &&
                HarmonyTimes(dump + "\nsurface [App]:\n22", "App").Length == 0, "RenderService timestamps");
            var feed = new FrameFeed(null, "org.app");
            var first = new Sample();
            var notes = new List<string>();
            feed.Add("A", new long[] { 1, 10000000 }, false);
            feed.Add("A", new long[] { 10000000, 20000000, 30000000 }, false);
            feed.Add("A", new long[] { 20000000, 30000000, 60000000 }, false);
            feed.Take(first, notes);
            PerfSampler.Check(first.FrameMs.SequenceEqual(new double[] { 10, 10, 30 }) && first.Fps == 60, "overlap and FPS");
            var next = new Sample();
            feed.Add("A", new long[] { 100, 90000000, 110000000 }, false);
            feed.Add("B", new long[] { 120000000, 130000000 }, false);
            feed.Take(next, notes);
            PerfSampler.Check(next.FrameMs.SequenceEqual(new double[] { 20 }) && notes.Count == 1, "rollover and layer change");
        }
    }
}
