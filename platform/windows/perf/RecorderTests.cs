using System;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    internal sealed partial class AndroidRecorder
    {
        private const string TestChannel = "44a66755-60b5-44b3-ba3a-44912c037549";
        private const string TestLayer = "SurfaceView[com.game/.Main](BLAST)#7";
        private const long TestOrigin = 987654321000L;

        private static string Base64(string text)
        {
            return Convert.ToBase64String(Encoding.UTF8.GetBytes(text));
        }

        private static string Fixture(string key, int seq, bool resumed = false)
        {
            string payload = (resumed ? "XPIN_RESUMED=1\n" : "") + String.Format(CultureInfo.InvariantCulture,
                "cpu {0} 0 0 {1} 0 0 0 0\nstatus: 3\nlevel: 71\nscale: 100\nvoltage: 4000\ntemperature: 303\nXPIN_CURRENT=-500000\n",
                20 * seq, 80 * seq);
            // The Java worker retains the exact overlap when reducing a window.
            string times = String.Format(CultureInfo.InvariantCulture, "{0},{1}", (seq + 1) * 20000000L, (seq + 2) * 20000000L);
            return String.Format(CultureInfo.InvariantCulture, "XP1|{0}|{1}|{2}|bct|{3}|{4},{5}|end\n",
                key, seq, TestOrigin + seq * 100000000L, Base64(payload), Base64(TestLayer), times);
        }

        private static string Snapshot(string key, int first, int head)
        {
            var output = new StringBuilder("XPHEAD " + key + " " + head.ToString(CultureInfo.InvariantCulture) + "\n");
            for (int i = first; i <= head; i++) output.Append(Fixture(key, i));
            return output.Append("XPEND\n").ToString();
        }

        private sealed class MockTransport : IRecorderTransport
        {
            private string key;
            private int pulls, recoveries;
            public bool Stopped, Uploaded, FailUpload, Cleaned, Waiting;
            public string Shell(string command, CancellationToken token, int timeoutMs)
            {
                token.ThrowIfCancellationRequested();
                if (command.Contains("mkdir "))
                {
                    key = Regex.Match(command, @"xpin-perf-([A-F0-9-]{36})").Groups[1].Value;
                    PerfSampler.Check(key.Length == 36 && command.Contains("umask 077"), "private recorder session");
                    return "XPIN_CREATED\n";
                }
                PerfSampler.Check(command.Contains("/data/local/tmp/xpin-perf-" + key), "session directory");
                if (command.Contains(": > stop")) { Cleaned = true; return ""; }
                if (command.Contains("app_process"))
                    PerfSampler.Check(Uploaded && command.Contains("XPinRecorder " + key + " 'com.game' '" + TestLayer + "' bct"),
                        "app_process command and manual layer");
                return key + " " + TestOrigin.ToString(CultureInfo.InvariantCulture) + " " + TestChannel + "\n";
            }
            public void Upload(string path, byte[] archive, CancellationToken token)
            {
                if (FailUpload) throw new IOException();
                Uploaded = path == "/data/local/tmp/xpin-perf-" + key + "/worker.zip" && archive.Length > 0;
            }
            public string Request(string channel, string message, CancellationToken token)
            {
                PerfSampler.Check(channel == TestChannel && message.StartsWith(key + " "), "recorder handshake identity");
                if (message == key + " ping\n") return "OK\n";
                if (message == key + " stop\n") { Stopped = true; return ""; }
                if (Waiting) return "WAIT\n";
                switch (++pulls)
                {
                    case 1:
                        PerfSampler.Check(message == key + " bct 0\n", "initial cache cursor");
                        return Snapshot(key, 0, 0);
                    case 2: throw new IOException("mock disconnection");
                    case 3: return Snapshot(key, 1, 2).Replace("XPEND\n", "");
                    default:
                        PerfSampler.Check(message == key + " bct 1\n", "retransmission cursor");
                        return Snapshot(key, 1, 2);
                }
            }
            public bool Reconnect(CancellationToken token) { return ++recoveries >= 2; }
        }

        private static void TestRecovery(byte[] worker)
        {
            var transport = new MockTransport();
            var token = CancellationToken.None;
            using (var session = new AndroidRecorder(transport, "com.game", TestLayer, worker))
            {
                Sample first = session.Read(token).Single();
                PerfSampler.Check(first.FrameMs.Length == 0 && first.Cpu == null && first.Power == 2 &&
                    first.Temperature == 30.3 && first.Battery == 71 && first.Layer == TestLayer, "worker sample");
                for (int i = 0; i < 3; i++)
                    PerfSampler.Check(session.Read(token).Length == 0 && !String.IsNullOrEmpty(session.Status), "empty retry");
                Sample[] recovered = session.Read(token);
                PerfSampler.Check(recovered.Length == 2 && recovered[0].Recovered && !recovered[1].Recovered &&
                    recovered.All(s => s.Cpu == 20 && s.Fps == 50 && s.FrameMs.Single() == 20 && s.Missing == 0) &&
                    recovered[0].DeviceSeconds > first.DeviceSeconds && recovered[1].DeviceSeconds > recovered[0].DeviceSeconds,
                    "transactional backfill");
            }
            PerfSampler.Check(transport.Stopped, "recorder socket cleanup");
            transport = new MockTransport { FailUpload = true };
            try
            {
                using (var session = new AndroidRecorder(transport, "com.game", TestLayer, worker)) session.Read(token);
            }
            catch (IOException) { }
            PerfSampler.Check(transport.Cleaned, "recorder startup rollback");
            transport = new MockTransport { Waiting = true };
            bool expired = false;
            try
            {
                using (var session = new AndroidRecorder(transport, "com.game", TestLayer, worker))
                    for (int i = 0; i < 5; i++) session.Read(token);
            }
            catch (RecorderExpiredException) { expired = true; }
            PerfSampler.Check(expired && transport.Stopped, "stalled worker release");
        }

        private static void TestRing()
        {
            const string key = "SESSION";
            var ring = new RecorderRing(key, TestOrigin, 0);
            ring.Decode(Snapshot(key, 0, 0), 1);
            string valid = Snapshot(key, 1, 2);
            foreach (string broken in new[] {
                valid.Replace("XPEND\n", ""), valid.Replace("SESSION", "WRONG"),
                valid.Replace("XP1|SESSION|2|", "XP1|SESSION|1|"),
                valid.Replace((TestOrigin + 200000000L).ToString(), TestOrigin.ToString()),
                valid.Replace("60000000,80000000", "60000000,60000000"),
                valid.Replace("|bct|", "|bct|!") })
            {
                bool failed = false;
                try { ring.Decode(broken, 1); }
                catch (InvalidDataException) { failed = true; }
                PerfSampler.Check(failed && ring.Next == 1, "malformed cache reply rollback");
            }
            PerfSampler.Check(ring.Decode(valid, 1).All(s => s.Cpu == 20 && s.Fps == 50) &&
                ring.Decode(Snapshot(key, 3, 2), 1).Length == 0, "retry preserves baselines");
            Sample[] tail = ring.Decode(Snapshot(key, 11, 130), 20);
            PerfSampler.Check(tail.Length == 120 && tail[0].Missing == 8 && tail[0].FrameMs.Length == 0 &&
                tail[0].Cpu == null && tail[1].Cpu == 20 && tail[1].Fps == 50 && ring.Next == 131, "120 slot rollover");
            string resumed = "XPHEAD SESSION 131\n" + Fixture(key, 131, true) + "XPEND\n";
            Sample point = ring.Decode(resumed, 20).Single();
            PerfSampler.Check(point.Cpu == null && point.FrameMs.Length == 0, "resume resets baselines");
        }

        private static void TestTransport()
        {
            // A pre-positioned reply fails if the outgoing service or packet
            // framing changes. These tests open neither a socket nor a phone.
            using (var stream = new MemoryStream())
            {
                byte[] request = Encoding.ASCII.GetBytes("0005sync:");
                stream.Position = request.Length;
                byte[] response = Encoding.ASCII.GetBytes("OKAY");
                stream.Write(response, 0, response.Length);
                stream.Position = 0;
                RecorderTransport.SelectService(stream, "sync:");
                PerfSampler.Check(stream.ToArray().Take(request.Length).SequenceEqual(request), "ADB service selection");
            }
            using (var stream = new MemoryStream())
            {
                string path = "/data/local/tmp/xpin-perf-" + TestChannel + "/worker.zip";
                byte[] bytes = new byte[65539];
                int payload = 8 + path.Length + ",33152".Length + 16 + bytes.Length + 8;
                stream.Position = payload;
                byte[] response = Encoding.ASCII.GetBytes("OKAY\0\0\0\0");
                stream.Write(response, 0, response.Length);
                stream.Position = 0;
                RecorderTransport.SendArchive(stream, path, bytes);
                PerfSampler.Check(stream.Position == payload + 8, "ADB SYNC chunking");
            }
        }

        public static void SelfTest()
        {
            byte[] worker = Available ? EmbeddedArchive() : new byte[] { 1 };
            if (Available)
            {
                using (var zip = new ZipArchive(new MemoryStream(worker), ZipArchiveMode.Read))
                using (var file = zip.GetEntry("classes.dex").Open())
                using (var reader = new BinaryReader(file))
                    PerfSampler.Check(Encoding.ASCII.GetString(reader.ReadBytes(4)) == "dex\n", "embedded DEX");
            }
            TestTransport();
            TestRing();
            TestRecovery(worker);
        }
    }
}
