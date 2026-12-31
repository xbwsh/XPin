using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading;

namespace XPin
{
    internal sealed class ChargeSampler : ISampler
    {
        private readonly Device device;
        private PowerZ meter;
        private IOSPerf apple;
        private string meterError;

        public ChargeSampler(Device device, string target)
        {
            this.device = device;
            if (!String.IsNullOrEmpty(target))
            {
                try { meter = new PowerZ(target); }
                catch (IOException ex) { meterError = ex.Message; }
            }
        }

        public static Dictionary<string, string> Meters()
        {
            return PowerZ.Enumerate();
        }

        private Battery ReadBattery(CancellationToken token, int timeout)
        {
            switch (device.Platform)
            {
                case "Android":
                    return Battery.Android(Tools.Shell(device, "dumpsys battery", token, timeout));
                case "Harmony":
                    return Battery.Harmony(Tools.Shell(device, "hidumper -s BatteryService -a -i", token, timeout));
                case "iOS":
                    if (device.AppleBridge)
                    {
                        if (apple == null) apple = IOSPerf.OpenBattery(device);
                        try { return apple.ReadBattery(token, timeout); }
                        catch { apple.Dispose(); apple = null; throw; }
                    }
                    const string domain = "com.apple.mobile.battery";
                    var args = device.Wireless ? new[] { "-n", "-u", device.Id, "-q", domain }
                                               : new[] { "-u", device.Id, "-q", domain };
                    return Battery.IOS(Tools.Run("ideviceinfo", args, token, timeout));
                default:
                    throw new ArgumentException("不支持此设备平台");
            }
        }

        private static double Now()
        {
            return Stopwatch.GetTimestamp() / (double)Stopwatch.Frequency;
        }

        private static string State(Battery battery)
        {
            if (!battery.Level.HasValue) return "未读到有效电量";
            if (battery.Charging == true) return battery.Level == 100 ? "已充满" : "充电中";
            if (battery.External == true) return "外接供电";
            if (battery.External == false) return "放电中";
            return "已读取电量";
        }

        public Sample Read(CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            var sample = new Sample();
            double start = Now();
            if (meter != null)
            {
                try
                {
                    meter.Read(sample);
                    sample.MeterSeconds = Now();
                }
                catch (IOException ex)
                {
                    // Do not reuse the same path: another meter may be plugged into that port.
                    meterError = ex.Message;
                    meter.Dispose();
                    meter = null;
                }
            }

            token.ThrowIfCancellationRequested();
            try
            {
                // A stalled phone cannot consume the next meter tick. Keep the actual
                // time of each observation so USB integration excludes command latency.
                int timeout = meter == null ? 3000 : Math.Max(1, 950 - (int)(1000 * (Now() - start)));
                var battery = ReadBattery(token, timeout);
                if (battery == null)
                    sample.Note = "正在连接 iOS 电池服务…";
                else
                {
                    sample.Battery = battery.Level;
                    sample.Temperature = battery.Temperature;
                    if (battery.Level.HasValue) sample.BatterySeconds = Now();
                    sample.Note = State(battery);
                }
            }
            catch (OperationCanceledException) { throw; }
            catch (Exception ex)
            {
                // A valid USB reading still belongs to this tick if the phone is offline.
                sample.Note = ex.Message;
            }
            if (meterError != null) sample.Note += " · " + meterError;
            return sample;
        }

        public void Dispose()
        {
            if (apple != null)
            {
                apple.Dispose();
                apple = null;
            }
            if (meter != null)
            {
                meter.Dispose();
                meter = null;
            }
        }

        private static void Require(bool success, string field)
        {
            if (!success) throw new InvalidDataException("ChargeTest self-test: " + field);
        }

        public static void SelfTest()
        {
            var android = Battery.Android("  level: 125\r\nscale: 250\r\nstatus: 2\nUSB powered: true\ntemperature: 298\nvoltage: 4120");
            Require(android.Level == 50 && android.Charging == true && android.External == true &&
                    android.Temperature == 29.8 && android.Voltage == 4.12, "Android");
            Require(Battery.Android("level: 0\nstatus: 3").Level == 0 &&
                    Battery.Android("level: 20\nscale: 0").Level == null &&
                    Battery.Android("level: 95\nscale: 90").Level == null &&
                    Battery.Android("level: 90\nscale: invalid").Level == null, "Android scale");
            Require(Battery.Android("voltage: 3\nXPIN_VOLTAGE=3875\nstatus: 3").Voltage == 3.875 &&
                    Battery.Android("voltage: 3\nstatus: 3").External == false &&
                    Battery.Android("status: 2\nUSB powered: false\nAC powered: false\nWireless powered: false").Charging == false,
                    "Android units and supply");

            var harmony = Battery.Harmony("present: 1\ncapacity: 0\npluggedType: 1\nchargingStatus: 1\nvoltage: 4000000");
            Require(harmony.Level == 0 && harmony.Charging == true && harmony.Voltage == 4, "Harmony");
            Require(Battery.Harmony("present: 0\ncapacity: 0").Level == null &&
                    Battery.Harmony("capacity: -1\nbatteryLevel: 90").Level == null &&
                    Battery.Harmony("batteryLevel: 0.42").Level == 42 &&
                    Battery.Harmony("batteryLevel: 1.0").Level == 100 &&
                    Battery.Harmony("batteryLevel: 1%").Level == 1 &&
                    Battery.Harmony("batteryLevel: 62").Level == 62 &&
                    Battery.Harmony("capacity: 72\npluggedType: -1\nchargingStatus: 1").Charging == null,
                    "Harmony capacity");
            for (int i = 0; i <= 7; i++)
                Require(Battery.Harmony("batteryLevel: " + i).Level == null, "Harmony status enum");

            var ios = Battery.IOS("BatteryCurrentCapacity: 87\nBatteryIsCharging: true\nExternalConnected: 1");
            Require(ios.Level == 87 && ios.Charging == true && ios.External == true &&
                    Battery.IOS("CurrentCapacity: 0\nIsBatteryCharging: NO").Charging == false &&
                    Battery.IOS("BatteryCurrentCapacity: 101").Level == null, "iOS");

            var frame = new byte[64];
            frame[0] = 0x41;
            BitConverter.GetBytes((40 << 22) | 1).CopyTo(frame, 4);
            BitConverter.GetBytes(9000000).CopyTo(frame, 8);
            BitConverter.GetBytes(-2500000).CopyTo(frame, 12);
            var reading = new Sample();
            Require(PowerZ.Parse(frame, 48, reading) && reading.Voltage == 9 && reading.Current == 2.5 &&
                    reading.Power == 22.5, "KM003C ADC");
            BitConverter.GetBytes(2500000).CopyTo(frame, 12);
            Require(PowerZ.Parse(frame, 64, reading) && reading.Power == -22.5, "KM003C current direction");
            Require(!PowerZ.Parse(frame, 47, reading), "KM003C short reply");
            frame[4] = 2;
            Require(!PowerZ.Parse(frame, 64, reading), "KM003C wrong attribute");
            frame[4] = 1;
            BitConverter.GetBytes(int.MinValue).CopyTo(frame, 28);
            Require(!PowerZ.Parse(frame, 64, reading), "KM003C invalid average");
        }
    }
}
