using System;
using System.IO;
using System.Linq;
using System.Threading;

namespace XPin
{
    static class ThermalTests
    {
        static void Main()
        {
            var dir = Path.Combine(Path.GetTempPath(), "xpin-thermal-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(dir);
            try { SelfTest(dir); }
            finally
            {
                foreach (var name in new[] { "capture.xthermal", "temperatures.csv", "layout.json",
                    "regions.csv", "selection.csv", "interrupted.xthermal" })
                    File.Delete(Path.Combine(dir, name));
                Directory.Delete(dir);
            }
            Console.WriteLine("C200 Pro discovery, matrices, timebase, replay and interruption tests passed.");
        }

        static void Verify(bool valid, string message)
        {
            if (!valid) throw new InvalidDataException("C200 Pro self-test: " + message);
        }

        public static void SelfTest(string tempFolder)
        {
            const string id = @"@device_pnp_\\?\usb#vid_12d1&pid_4323&mi_00#7&2ab&0&1#{65e8773d-8f56-11d0-a3b9-00a0c9223196}\global";
            const string listing = "[dshow @ 01] \"Iray MCamera\" (video)\r\n[dshow @ 01]   Alternative name \"" + id + "\"\r\n";
            Verify(ThermalCamera.Select(listing) == id, "DirectShow PnP identifier");
            Verify(ThermalCamera.Select("DirectShow video devices\n" + listing.Replace(" (video)", "")) == id,
                "legacy DirectShow PnP identifier");
            foreach (var bad in new[] { listing.Replace("12d1", "0000"), listing.Replace("Iray MCamera", "Webcam"),
                listing.Replace("video", "audio"), listing + listing })
            {
                bool rejected = false;
                try { ThermalCamera.Select(bad); } catch (IOException) { rejected = true; }
                Verify(rejected, "unrelated or ambiguous camera");
            }

            // No camera or phone. Exercise row padding, both endpoints of the sensor
            // and a center hotspot across the same transport and archive boundaries as live data.
            const int stride = 1296;
            var packet = new byte[480 * stride];
            for (int i = 0; i < 10; i += 2) packet[i] = 255;
            for (int i = 0; i < 192 * 256; i++)
            {
                int value = i == 128 * 192 + 96 ? 3200 : i == 0 ? 2900 : 3000;
                int offset = 2 * i + 10;
                int n = (offset / 1280) * stride + offset % 1280;
                packet[n] = (byte)value; packet[n + 1] = (byte)(value >> 8);
            }
            var a = ThermalFrame.Decode(packet, stride, null, 1700000000000);
            Verify(a != null && a.Full.HotX == 96 && a.Full.HotY == 128 &&
                a.At(0, 0) == 16.85 && a.At(191, 255) == 26.85 && a.Full.Max == 46.85, "sensor coordinates");
            var box = new ThermalBox { x0 = 96, x1 = 96, y0 = 128, y1 = 129 };
            var region = a.Measure(box);
            Verify(Math.Abs(region.Mean - 36.85) < 1e-6 && region.Min == 26.85 && region.Max == 46.85, "inclusive ROI");
            packet[1280] = 100;
            Verify(ThermalFrame.Decode(packet, stride, a, 1) == null, "duplicate matrix");
            packet[0] = 0;
            Verify(ThermalFrame.Decode(packet, stride, null, 1) == null, "unmarked image");
            packet[0] = 255; packet[11] = 255;
            Verify(ThermalFrame.Decode(packet, stride, null, 1) == null, "out-of-range value");
            packet[11] = 12;
            var b = ThermalFrame.Decode(packet, stride, a, 1700000000250);
            Verify(b != null && ThermalFrame.Decode(new byte[10], stride, null, 1) == null, "changed matrix and short read");

            // The shared self-test owns a fresh, flat temporary directory and removes its files.
            string folder = tempFolder;
            var layout = new ThermalLayout { startedAt = 721692800, firstFrameUS = 2000000,
                zones = new[] { new ThermalZone { box = box, id = Guid.NewGuid().ToString(), number = 1, name = "手机,背面" } } };
            using (var writer = new ThermalWriter(folder, layout))
            {
                writer.Append(a, 2000000, 1);
                writer.Append(b, 2250000, 2);
                writer.Finish(2.4);
            }
            Verify(ThermalLayout.Load(Path.Combine(folder, "layout.json")).zones[0].box.y1 == 129, "metadata");
            string path = Path.Combine(folder, "capture.xthermal");
            string csv = Path.Combine(folder, "selection.csv");
            using (var archive = new ThermalArchive(path))
            {
                Verify(archive.Count == 2 && !archive.Interrupted && archive.End == 400000 &&
                    archive.Index(249999) == 0 && archive.Index(250000) == 1, "timestamps");
                Verify(archive.Read(1).Bytes.SequenceEqual(b.Bytes) && archive.Read(0).Bytes.SequenceEqual(a.Bytes),
                    "matrix round trip");
                archive.ExportSelection(box, csv, CancellationToken.None);
                Verify(File.ReadAllLines(csv)[2].Contains(",46.85,26.85,36.85,96,128"), "ROI CSV");
            }
            var bytes = File.ReadAllBytes(path);
            string truncated = Path.Combine(folder, "interrupted.xthermal");
            File.WriteAllBytes(truncated, bytes.Take(bytes.Length - 21).ToArray());
            using (var interrupted = new ThermalArchive(truncated))
                Verify(interrupted.Count == 1 && interrupted.Interrupted, "crash recovery");
            bytes[bytes.Length - 21] ^= 32;
            File.WriteAllBytes(truncated, bytes);
            using (var corrupted = new ThermalArchive(truncated))
            {
                bool rejected = false;
                try { corrupted.Read(1); } catch (InvalidDataException) { rejected = true; }
                Verify(rejected, "zlib checksum");
            }
        }
    }
}
