using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text.RegularExpressions;

namespace XPin
{
    // Estimates whole-device draw only while the battery is discharging.
    // Keep the unit evidence local to one source on one device in this session.
    internal sealed class DischargePower
    {
        public const string AndroidCommand = "dumpsys battery 2>/dev/null; " +
            "c=$(cat /sys/class/power_supply/battery/current_now 2>/dev/null); echo XPIN_CURRENT=$c; " +
            "echo XPIN_VOLTAGE=$(cat /sys/class/power_supply/battery/voltage_now 2>/dev/null); " +
            "if [ -z \"$c\" ] || [ \"$c\" = 0 ]; then " +
            "echo XPIN_CURRENT_NOW=$(dumpsys battery get current_now 2>/dev/null); fi";

        private readonly Dictionary<string, double> scale = new Dictionary<string, double>();
        private static readonly Regex Field = new Regex(
            @"^\s*([a-zA-Z_ ]+?)\s*[:=]\s*([+-]?\d+(?:\.\d+)?)\s*(mA|uA|µA|μA)?\s*$");

        private double? Divisor(string source, double raw, string unit, Dictionary<string, double> fields)
        {
            if (unit.Length > 0) return unit == "mA" ? 1000 : 1000000;
            double value = Math.Abs(raw), known;
            if (value >= 100000) return scale[source] = 1000000;
            if (scale.TryGetValue(source, out known)) return known;
            if (source == "xpin_current")
            {
                // Linux power_supply specifies µA. A few devices expose mA instead.
                // Require a corroborating service reading before changing that scale.
                double reference, voltage, reported;
                bool millivolts = fields.TryGetValue("xpin_voltage", out voltage) && voltage >= 2500 && voltage <= 12000;
                if (value <= 20000 && (fields.TryGetValue("battery current", out reference) ||
                    fields.TryGetValue("current now", out reference)))
                {
                    double ratio = Math.Abs(reference) / value;
                    if ((Math.Abs(reference) >= 100000 && ratio >= 250 && ratio <= 4000) ||
                        (millivolts && fields.TryGetValue("voltage", out reported) && reported == Math.Floor(voltage / 1000) &&
                        Math.Abs(reference) >= 20 && Math.Abs(reference) <= 20000 && ratio >= 0.125 && ratio <= 8))
                        return scale[source] = 1000;
                }
                return 1000000;
            }
            double average;
            if (source == "nowcurrent" && fields.TryGetValue("currentaverage", out average) &&
                Math.Abs(average) >= 100000 && Math.Abs(average) <= 50000000) return scale[source] = 1000000;
            if (value >= 20 && value <= 6000) return scale[source] = 1000;
            return null;
        }

        public double? Read(string text, bool harmony, Battery battery)
        {
            if (battery.External != false || battery.Charging == true || !battery.Voltage.HasValue) return null;
            var fields = new Dictionary<string, double>();
            var units = new Dictionary<string, string>();
            foreach (string line in text.Split('\n'))
            {
                Match m = Field.Match(line);
                if (!m.Success) continue;
                string key = m.Groups[1].Value.ToLowerInvariant();
                double number;
                if (!Double.TryParse(m.Groups[2].Value, NumberStyles.Float, CultureInfo.InvariantCulture, out number)) continue;
                if (key == "nowcurrent" && fields.ContainsKey(key)) return null;
                fields[key] = number;
                units[key] = m.Groups[3].Value;
            }
            var sources = harmony ? new[] { "nowcurrent" } :
                new[] { "xpin_current", "battery current", "xpin_current_now", "current now", "current_now" };
            foreach (string key in sources)
            {
                double raw;
                if (!fields.TryGetValue(key, out raw) || raw == 0 || raw == -1 || Math.Abs(raw) > 50000000) continue;
                double? divisor = Divisor(key, raw, units[key], fields);
                if (!divisor.HasValue) continue;
                double watts = Math.Abs(raw) * battery.Voltage.Value / divisor.Value;
                if (watts > 0 && watts <= 40) return watts;
            }
            return null;
        }

        public static void SelfTest()
        {
            var power = new DischargePower();
            const string android = "voltage: 4000\nlevel: 55\ntemperature: 318\nstatus: 3\nXPIN_CURRENT=-500000\n";
            Battery a = Battery.Android(android);
            PerfSampler.Check(a.Level == 55 && a.Temperature == 31.8 && power.Read(android, false, a) == 2 &&
                power.Read(android, false, Battery.Android(android + "USB powered: true")) == null, "Android discharge and external power");
            const string vendor = "voltage: 3\nXPIN_VOLTAGE=3875\nBattery current: 347\nstatus: 3\nXPIN_CURRENT=238";
            double? watts = new DischargePower().Read(vendor, false, Battery.Android(vendor));
            PerfSampler.Check(watts.HasValue && Math.Abs(watts.Value - 0.92225) < 1e-8, "vendor mA");
            const string harmony = "chargingStatus: 0\npluggedType: 0\nvoltage: 4000000\nnowCurrent: -1100";
            Battery h = Battery.Harmony(harmony);
            PerfSampler.Check(power.Read(harmony, true, h) == 4.4 && power.Read(harmony + " µA", true, h) == 0.0044 &&
                !power.Read(harmony + "\nnowCurrent: 200", true, h).HasValue, "Harmony units and duplicate fields");
        }
    }
}
