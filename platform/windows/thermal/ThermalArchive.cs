using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Runtime.Serialization.Json;
using System.Text;
using System.Threading;

namespace XPin
{
    // The field names in these three data contracts also belong to Swift's layout.json.
    public sealed class ThermalBox
    {
        public int x0, y0, x1, y1;
        public bool Valid()
        {
            return x0 >= 0 && x0 <= x1 && x1 < 192 && y0 >= 0 && y0 <= y1 && y1 < 256;
        }
    }

    public sealed class ThermalZone
    {
        public string id, name;
        public int number;
        public ThermalBox box;
        public override string ToString() { return number + "   " + name; }
    }

    public sealed class ThermalLayout
    {
        public double startedAt; // Foundation Date, seconds since 2001-01-01 UTC
        public long firstFrameUS;
        public ThermalZone[] zones;

        public bool Valid()
        {
            var ids = new HashSet<Guid>();
            var names = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var numbers = new HashSet<int>();
            if (zones == null || firstFrameUS < 0 || firstFrameUS > 315576000000000 ||
                double.IsInfinity(startedAt) || double.IsNaN(startedAt)) return false;
            foreach (var z in zones)
            {
                Guid id;
                if (z == null || z.box == null || !z.box.Valid() || z.number < 1 || !numbers.Add(z.number) ||
                    !Guid.TryParse(z.id, out id) || !ids.Add(id) || String.IsNullOrWhiteSpace(z.name) ||
                    z.name.Any(Char.IsControl) || !names.Add(z.name.Trim())) return false;
            }
            return true;
        }

        internal static ThermalLayout Load(string path)
        {
            using (var f = File.OpenRead(path))
            {
                if (f.Length > 1048576) throw new InvalidDataException("测温框文件过大");
                var layout = new DataContractJsonSerializer(typeof(ThermalLayout)).ReadObject(f) as ThermalLayout;
                if (layout == null || !layout.Valid()) throw new InvalidDataException("测温框布局无效");
                return layout;
            }
        }
        internal void Save(string path)
        {
            if (!Valid()) throw new InvalidDataException("请检查测温框坐标和名称");
            using (var f = new FileStream(path, FileMode.CreateNew, FileAccess.Write))
                new DataContractJsonSerializer(typeof(ThermalLayout)).WriteObject(f, this);
        }
    }

    sealed class ThermalFrame
    {
        public const int Size = 192 * 256 * 2;
        public readonly byte[] Bytes;
        public readonly Stats Full;
        public readonly long Received;
        public struct Stats
        {
            public double Max, Min, Mean;
            public int HotX, HotY;
        }
        public static double Celsius(int k) { return (k * 10 - 27315) / 100.0; }
        public int Raw(int i) { return Bytes[2 * i] | (Bytes[2 * i + 1] << 8); }
        public double At(int x, int y) { return Celsius(Raw(y * 192 + x)); }

        public ThermalFrame(byte[] payload, long received)
        {
            if (payload.Length != Size) throw new InvalidDataException("温度矩阵长度错误");
            Bytes = payload;
            Received = received;
            Full = Measure(new ThermalBox { x1 = 191, y1 = 255 });
        }

        public Stats Measure(ThermalBox region)
        {
            if (!region.Valid()) throw new InvalidDataException("测温框超出传感器范围");
            int max = -1, min = 65536, sum = 0, hot = 0;
            for (int y = region.y0; y <= region.y1; y++)
            for (int i = 192 * y + region.x0; i <= 192 * y + region.x1; i++)
            {
                int value = Raw(i);
                if (value > max) { max = value; hot = i; }
                if (value < min) min = value;
                sum += value;
            }
            if (min < 2531 || max > 8232) throw new InvalidDataException("温度矩阵超出 C200 Pro 量程");
            int points = (region.x1 - region.x0 + 1) * (region.y1 - region.y0 + 1);
            return new Stats { Max = Celsius(max), Min = Celsius(min), Mean = sum / (10.0 * points) - 273.15,
                               HotX = hot % 192, HotY = hot / 192 };
        }

        // DirectShow's unconverted 640 x 480 YUY2 packets. The rest of the image is not temperature data.
        public static ThermalFrame Decode(byte[] source, int stride, ThermalFrame previous, long received)
        {
            const int rows = 1280;
            if (stride < rows || source.Length < (long)((Size + 9) / rows) * stride + (Size + 9) % rows + 1)
                return null;
            for (int j = 0; j < 10; j += 2)
                if (source[j] != 255 || source[j + 1] != 0) return null;
            var bytes = new byte[Size];
            for (int i = 0; i < Size;)
            {
                int offset = (i + 10) % rows, length = Math.Min(rows - offset, Size - i);
                Buffer.BlockCopy(source, (i + 10) / rows * stride + offset, bytes, i, length);
                i += length;
            }
            if (previous != null && bytes.SequenceEqual(previous.Bytes)) return null;
            try { return new ThermalFrame(bytes, received); }
            catch (InvalidDataException) { return null; }
        }
    }

    // Same independent zlib blocks as XPinCore/Sources/XPinCore/Thermal/Recording.swift.
    static class ThermalCodec
    {
        public static readonly byte[] Magic = Encoding.ASCII.GetBytes("XPIN-C200/1 192x256 LE16 dK zlib\n");
        public const int MaxBlock = 98347;
        public static readonly CultureInfo Invariant = CultureInfo.InvariantCulture;

        // Framework DeflateStream uses raw RFC 1951. Add and verify the RFC 1950 framing.
        static uint Adler(byte[] bytes)
        {
            uint a = 1, b = 0;
            foreach (var v in bytes) { a = (a + v) % 65521; b = (b + a) % 65521; }
            return (b << 16) | a;
        }

        public static byte[] Pack(byte[] bytes)
        {
            using (var output = new MemoryStream())
            {
                output.WriteByte(0x78); output.WriteByte(0x01);
                using (var compression = new DeflateStream(output, CompressionLevel.Fastest, true))
                    compression.Write(bytes, 0, bytes.Length);
                uint checksum = Adler(bytes);
                for (int i = 24; i >= 0; i -= 8) output.WriteByte((byte)(checksum >> i));
                if (output.Length > MaxBlock) throw new InvalidDataException("温度压缩块过大");
                return output.ToArray();
            }
        }
        public static byte[] Unpack(byte[] bytes)
        {
            var bad = new InvalidDataException("热像帧解压或校验失败");
            if (bytes.Length < 6 || bytes[0] != 0x78 || (bytes[1] & 32) != 0 ||
                (bytes[0] * 256 + bytes[1]) % 31 != 0) throw bad;
            byte[] raw = new byte[ThermalFrame.Size];
            using (var input = new MemoryStream(bytes, 2, bytes.Length - 6, false))
            using (var inflater = new DeflateStream(input, CompressionMode.Decompress))
            {
                int n;
                for (int off = 0; off < raw.Length; off += n)
                {
                    n = inflater.Read(raw, off, raw.Length - off);
                    if (n <= 0) throw bad;
                }
                if (inflater.ReadByte() != -1) throw bad;
            }
            uint checksum = Adler(raw);
            for (int i = 0; i < 4; i++)
                if (bytes[bytes.Length - i - 1] != (byte)(checksum >> (8 * i))) throw bad;
            return raw;
        }
    }

    sealed class ThermalWriter : IDisposable
    {
        readonly BinaryWriter writer;
        readonly StreamWriter table, regions;
        readonly ThermalLayout layout;
        long last = -1;
        public int Count { get; private set; }

        public ThermalWriter(string folder, ThermalLayout metadata)
        {
            Directory.CreateDirectory(folder);
            layout = metadata;
            try
            {
                writer = new BinaryWriter(new FileStream(Path.Combine(folder, "capture.xthermal"),
                    FileMode.CreateNew, FileAccess.Write, FileShare.Read));
                writer.Write(ThermalCodec.Magic);
                layout.Save(Path.Combine(folder, "layout.json"));
                table = Csv(Path.Combine(folder, "temperatures.csv"), false);
                table.WriteLine("received_unix_ms,center_c,max_c,min_c,mean_c,hot_x,hot_y,elapsed_us,frame");
                regions = Csv(Path.Combine(folder, "regions.csv"), true);
                regions.Write("接收时间_unix_ms,测试用时_s,帧序号,采样段");
                foreach (var z in layout.zones)
                    foreach (string field in new[] { "最高_℃", "平均_℃", "最低_℃", "热点X", "热点Y" })
                        regions.Write(",\"框" + z.number + " " + z.name.Replace("\"", "\"\"") + " " + field + "\"");
                regions.WriteLine();
            }
            catch { Dispose(); throw; }
        }

        static StreamWriter Csv(string path, bool bom)
        {
            return new StreamWriter(new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read),
                new UTF8Encoding(bom)) { AutoFlush = true };
        }
        public void Append(ThermalFrame frame, long us, int segment)
        {
            long elapsed = us - layout.firstFrameUS;
            if (elapsed <= last || (Count == 0 && elapsed != 0)) throw new InvalidDataException("热像帧时间倒退");
            var block = ThermalCodec.Pack(frame.Bytes);
            writer.Write(elapsed); writer.Write(frame.Received); writer.Write(block.Length); writer.Write(block);
            writer.Flush();
            last = elapsed;
            var full = frame.Full;
            table.WriteLine(String.Format(ThermalCodec.Invariant,
                "{0},{1:F2},{2:F2},{3:F2},{4:F2},{5},{6},{7},{8}", frame.Received, frame.At(96, 128),
                full.Max, full.Min, full.Mean, full.HotX, full.HotY, elapsed, Count));
            var row = new StringBuilder();
            row.AppendFormat(ThermalCodec.Invariant, "{0},{1:F6},{2},{3}", frame.Received, us / 1e6, Count, segment);
            foreach (var z in layout.zones)
            {
                var stats = frame.Measure(z.box);
                row.AppendFormat(ThermalCodec.Invariant, ",{0:F2},{1:F3},{2:F2},{3},{4}",
                    stats.Max, stats.Mean, stats.Min, stats.HotX, stats.HotY);
            }
            regions.WriteLine(row.ToString());
            Count++;
        }

        public void Finish(double seconds)
        {
            if (Count > 0)
            {
                long end = (long)(seconds * 1e6) - layout.firstFrameUS;
                writer.Write(Math.Min(last + 1000000, Math.Max(last + 1000, end)));
                writer.Write(0L); writer.Write(0);
            }
        }
        public void Dispose()
        {
            using (writer) using (table) using (regions) { }
        }
    }

    sealed class ThermalArchive : IDisposable
    {
        struct FrameInfo { public long Time, Received, Offset; public int Length; }
        readonly List<FrameInfo> frames = new List<FrameInfo>();
        readonly BinaryReader source;
        public bool Interrupted { get; private set; }
        public long End { get; private set; }
        public int Count { get { return frames.Count; } }
        public long At(int index) { return frames[index].Time; }

        public ThermalArchive(string path)
        {
            source = new BinaryReader(File.OpenRead(path));
            try
            {
                var stream = source.BaseStream;
                if (!source.ReadBytes(ThermalCodec.Magic.Length).SequenceEqual(ThermalCodec.Magic))
                    throw new InvalidDataException("不支持此热像文件");
                Interrupted = true;
                while (stream.Length - stream.Position >= 20)
                {
                    var f = new FrameInfo { Time = source.ReadInt64(), Received = source.ReadInt64(),
                        Length = source.ReadInt32(), Offset = stream.Position };
                    if (f.Time < 0 || f.Time > long.MaxValue / 1000 ||
                        (Count == 0 ? f.Time != 0 : f.Time <= At(Count - 1)) ||
                        f.Length < 0 || f.Length > ThermalCodec.MaxBlock)
                        throw new InvalidDataException("热像记录时间或数据长度无效");
                    if (f.Length == 0)
                    {
                        if (f.Received != 0 || f.Offset != stream.Length) throw new InvalidDataException("结束标记无效");
                        End = f.Time; Interrupted = false; break;
                    }
                    if (stream.Length - f.Offset < f.Length) break;
                    frames.Add(f);
                    stream.Position += f.Length;
                }
                if (Count == 0) throw new InvalidDataException("记录中没有完整热像帧");
                if (Interrupted) End = At(Count - 1) + 1000;
            }
            catch { Dispose(); throw; }
        }
        public int Index(long us)
        {
            int lo = 0, hi = Count;
            while (lo < hi)
            {
                int mid = lo + (hi - lo) / 2;
                if (At(mid) <= us) lo = mid + 1;
                else hi = mid;
            }
            return Math.Max(0, lo - 1);
        }
        public ThermalFrame Read(int index)
        {
            var f = frames[index];
            source.BaseStream.Position = f.Offset;
            return new ThermalFrame(ThermalCodec.Unpack(source.ReadBytes(f.Length)), f.Received);
        }
        public void ExportSelection(ThermalBox box, string target, CancellationToken token)
        {
            string tmp = Path.Combine(Path.GetDirectoryName(target), Path.GetRandomFileName());
            try
            {
                using (var csv = new StreamWriter(new FileStream(tmp, FileMode.CreateNew, FileAccess.Write)))
                {
                    csv.WriteLine("received_unix_ms,elapsed_us,frame,x0,y0,x1,y1,max_c,min_c,mean_c,hot_x,hot_y");
                    for (int i = 0; i < Count; i++)
                    {
                        token.ThrowIfCancellationRequested();
                        var frame = Read(i);
                        var stats = frame.Measure(box);
                        csv.WriteLine(String.Format(ThermalCodec.Invariant,
                            "{0},{1},{2},{3},{4},{5},{6},{7:F2},{8:F2},{9:F2},{10},{11}",
                            frame.Received, At(i), i, box.x0, box.y0, box.x1, box.y1, stats.Max, stats.Min,
                            stats.Mean, stats.HotX, stats.HotY));
                    }
                }
                File.Move(tmp, target);
            }
            finally { if (File.Exists(tmp)) File.Delete(tmp); }
        }
        public void Dispose() { source.Dispose(); }
    }
}
