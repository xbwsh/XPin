using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;

namespace XPin
{
    // Decodes XPinRing.snapshot. The cursor belongs to the client. A truncated
    // response must leave both the cursor and the frame/CPU baselines untouched.
    internal sealed class RecorderRing
    {
        private sealed class Record
        {
            public long Clock;
            public string Raw;
            public readonly List<Tuple<string, long[]>> Windows = new List<Tuple<string, long[]>>();
        }

        private static readonly Encoding Utf8 = new UTF8Encoding(false, true);
        private readonly string session;
        private readonly long origin;
        private readonly double offset;
        private readonly DischargePower power = new DischargePower();
        private PerfSampler.CpuCounters cpu = new PerfSampler.CpuCounters();
        private FrameFeed frames = new FrameFeed(null, null);
        private long previous;
        public int Next { get; private set; }

        public RecorderRing(string session, long origin, double offset)
        {
            this.session = session;
            this.origin = origin;
            this.offset = offset;
        }

        private static InvalidDataException Invalid()
        {
            return new InvalidDataException("设备缓存回复不完整或顺序异常。");
        }

        private static long Integer(string value)
        {
            long n;
            if (!Int64.TryParse(value, NumberStyles.None, CultureInfo.InvariantCulture, out n)) throw Invalid();
            return n;
        }

        private static string DecodeText(string encoded, int limit)
        {
            if (encoded.Length > limit) throw Invalid();
            try { return Utf8.GetString(Convert.FromBase64String(encoded)); }
            catch (FormatException) { throw Invalid(); }
            catch (DecoderFallbackException) { throw Invalid(); }
        }

        private Record Parse(string line, int expected)
        {
            if (line.Length > 524288) throw Invalid();
            string[] parts = line.Split('|');
            if (parts.Length != 8 || parts[0] != "XP1" || parts[1] != session ||
                Integer(parts[2]) != expected || parts[7] != "end" || parts[4] != "bct") throw Invalid();
            var result = new Record { Clock = Integer(parts[3]), Raw = DecodeText(parts[5], 131072) };
            if (parts[6].Length == 0) return result;
            foreach (string window in parts[6].Split(';'))
            {
                string[] fields = window.Split(',');
                if (result.Windows.Count >= 16 || fields.Length < 2 || fields.Length > 2049) throw Invalid();
                string name = DecodeText(fields[0], 4096);
                if (name.Length == 0 || name.Any(Char.IsControl)) throw Invalid();
                long[] times = new long[fields.Length - 1];
                long prior = 0;
                for (int i = 0; i < times.Length; i++)
                {
                    long time = Integer(fields[i + 1]);
                    if (time <= prior || time == Int64.MaxValue) throw Invalid();
                    prior = times[i] = time;
                }
                result.Windows.Add(Tuple.Create(name, times));
            }
            return result;
        }

        public Sample[] Decode(string reply, double elapsed)
        {
            if (reply == "WAIT\n" && Next == 0) return new Sample[0];
            if (!reply.EndsWith("\nXPEND\n", StringComparison.Ordinal)) throw Invalid();
            string[] lines = reply.TrimEnd('\n').Split('\n');
            string[] header = lines[0].Split(' ');
            if (header.Length != 3 || header[0] != "XPHEAD" || header[1] != session) throw Invalid();
            long index = Integer(header[2]);
            if (index >= Int32.MaxValue || index < Next - 1) throw Invalid();
            int head = (int)index;
            int first = Math.Max(Next, head - 119);
            int count = head - first + 1;
            if (lines.Length != count + 2) throw Invalid();
            var records = new Record[count];
            long last = previous;
            for (int i = 0; i < count; i++)
            {
                Record r = Parse(lines[i + 1], first + i);
                if (r.Clock <= last || r.Clock < origin || (r.Clock - origin) / 1e9 + offset > elapsed + 2)
                    throw Invalid();
                last = r.Clock;
                records[i] = r;
            }

            int missing = first - Next;
            var samples = new Sample[count];
            for (int i = 0; i < count; i++)
            {
                Record r = records[i];
                bool resume = r.Raw.StartsWith("XPIN_RESUMED=1\n", StringComparison.Ordinal);
                if (resume || (i == 0 && missing != 0))
                {
                    cpu = new PerfSampler.CpuCounters();
                    frames = new FrameFeed(null, null);
                }
                foreach (var window in r.Windows) frames.Add(window.Item1, window.Item2, false);
                bool recovered = i + 1 < count;
                var notes = new List<string> { recovered ? "设备数据补录" : "设备缓存" };
                if (resume) notes.Add("设备从休眠恢复");
                if (i == 0 && missing != 0) notes.Add("缓存缺包 ×" + missing);
                Sample sample = PerfSampler.Measurements(r.Raw, false, frames, cpu, power, notes);
                sample.Missing = i == 0 ? missing : 0;
                sample.Recovered = recovered;
                sample.DeviceSeconds = offset + (r.Clock - origin) / 1e9;
                samples[i] = sample;
            }
            previous = last;
            Next = head + 1;
            return samples;
        }
    }
}
