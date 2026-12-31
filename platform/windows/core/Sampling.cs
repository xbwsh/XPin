using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.Serialization.Json;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace XPin
{
    interface ISampler : IDisposable
    {
        Sample Read(CancellationToken token);
    }

    interface IBatchSampler : ISampler
    {
        IEnumerable<Sample> ReadBatch(CancellationToken token);
        string Status { get; }
    }

    // Null means unavailable. Zero is a measurement, including for a USB meter.
    public sealed class Sample
    {
        public double Seconds;
        public long UtcMs;
        public int Segment;
        public int Missing;
        public bool Recovered;
        public double? DeviceSeconds;
        public string Layer;
        public double? AppCpu;
        public double? Fps, Low, Cpu, Power, Battery, Temperature, Voltage, Current;
        public double? MeterSeconds, BatterySeconds;
        public double? MeterAverageVoltage, MeterAverageCurrent, MeterAveragePower;
        public string MeterPort;
        public bool BatteryOnlyRow;
        public double[] FrameMs;
        public string Note;
        public double? SlowestFrame() { return FrameMs == null || FrameMs.Length == 0 ? (double?)null : FrameMs.Max(); }
        public Sample Copy() { return (Sample)MemberwiseClone(); }
        public bool HasData
        {
            get { return Fps.HasValue || AppCpu.HasValue || Cpu.HasValue || Power.HasValue || Battery.HasValue ||
                         Temperature.HasValue || Voltage.HasValue || Current.HasValue || Low.HasValue; }
        }
    }
}
