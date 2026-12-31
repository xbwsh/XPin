using System;
using System.Collections.Generic;
using System.Globalization;

namespace XPin
{
    // Device-reported battery values. Voltage is cell/pack voltage, never USB input.
    internal sealed class Battery
    {
        public double? Level, Temperature, Voltage;
        public bool? External, Charging;

        private static Dictionary<string, string> Fields(string text)
        {
            var fields = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (string line in text.Split('\n'))
            {
                int split = line.IndexOf(':');
                if (line.TrimStart().StartsWith("XPIN_VOLTAGE=", StringComparison.Ordinal))
                    split = line.IndexOf('=');
                if (split > 0)
                    fields[line.Substring(0, split).Trim()] = line.Substring(split + 1).Trim();
            }
            return fields;
        }

        private static int? Integer(Dictionary<string, string> fields, string key)
        {
            string text;
            int number;
            if (fields.TryGetValue(key, out text) &&
                int.TryParse(text, NumberStyles.Integer, CultureInfo.InvariantCulture, out number))
                return number;
            return null;
        }

        private static bool? Flag(Dictionary<string, string> fields, string key)
        {
            string text;
            if (!fields.TryGetValue(key, out text)) return null;
            switch (text.ToLowerInvariant())
            {
                case "1": case "yes": case "true": return true;
                case "0": case "no": case "false": return false;
                default: return null;
            }
        }

        private static double? Volts(Dictionary<string, string> fields, string key)
        {
            string text;
            double value;
            if (!fields.TryGetValue(key, out text) ||
                !double.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture, out value))
                return null;
            if (value >= 2500000 && value <= 12000000) return value / 1000000;
            if (value >= 2500 && value <= 12000) return value / 1000;
            // Some vendors truncate 3875 mV to "3". Don't report that as an exact voltage.
            if (value >= 2.5 && value <= 12 && value != Math.Truncate(value)) return value;
            return null;
        }

        public static Battery Android(string text)
        {
            var fields = Fields(text);
            var result = new Battery();
            if (Flag(fields, "present") == false) return result;
            int? level = Integer(fields, "level");
            int? scale = fields.ContainsKey("scale") ? Integer(fields, "scale") : 100;
            // Match ChargeTest's integer percentage export, including non-100 scales.
            if (scale > 0 && level >= 0 && level <= scale)
                result.Level = 100L * level.Value / scale.Value;
            int? temperature = Integer(fields, "temperature");
            if (temperature >= -400 && temperature <= 1000)
                result.Temperature = temperature / 10.0;
            result.Voltage = Volts(fields, "XPIN_VOLTAGE") ?? Volts(fields, "voltage");

            int? status = Integer(fields, "status");
            bool? powered = Flag(fields, "ac powered") | Flag(fields, "usb powered") |
                            Flag(fields, "wireless powered");
            if (Flag(fields, "dock powered") == true) powered = true;
            // Reject conflicting "charging" reports for discharge power even if a plug flag is missing.
            if (powered == true || status == 2 || status == 4 || status == 5) result.External = true;
            else if (status == 3 || powered == false) result.External = false;
            if (status >= 2 && status <= 5)
                result.Charging = powered & (status == 2 || status == 5);
            return result;
        }

        public static Battery Harmony(string text)
        {
            var fields = Fields(text);
            var result = new Battery();
            if (fields.ContainsKey("present") && Flag(fields, "present") != true) return result;
            if (fields.ContainsKey("capacity"))
            {
                int? level = Integer(fields, "capacity");
                if (level >= 0 && level <= 100) result.Level = level;
            }
            else
            {
                // batteryLevel can be a status enum (0..7). Only accept an unambiguous value.
                string raw;
                if (fields.TryGetValue("batteryLevel", out raw))
                {
                    bool marked = raw.EndsWith("%", StringComparison.Ordinal);
                    if (marked) raw = raw.Substring(0, raw.Length - 1).Trim();
                    double n;
                    if (double.TryParse(raw, NumberStyles.Float, CultureInfo.InvariantCulture, out n)
                        && n >= 0 && n <= 100 && (marked || n > 7 || (n <= 1 && raw.Contains("."))))
                        result.Level = Math.Round(!marked && n <= 1 ? n * 100 : n, MidpointRounding.AwayFromZero);
                }
            }
            result.Voltage = Volts(fields, "voltage");
            int? plugged = Integer(fields, "pluggedType");
            int? status = Integer(fields, "chargingStatus");
            if (plugged > 0 || status == 1 || status == 3) result.External = true;
            else if (plugged == 0 && (status == 0 || status == 2)) result.External = false;
            if (plugged >= 0 && status >= 0 && status <= 3)
                result.Charging = plugged > 0 && (status == 1 || status == 3);
            return result;
        }

        public static Battery IOS(string text)
        {
            var fields = Fields(text);
            var result = new Battery();
            int? capacity = Integer(fields, fields.ContainsKey("BatteryCurrentCapacity")
                ? "BatteryCurrentCapacity" : "CurrentCapacity");
            if (capacity >= 0 && capacity <= 100) result.Level = capacity;
            result.External = Flag(fields, "ExternalConnected");
            result.Charging = Flag(fields, "BatteryIsCharging") ?? Flag(fields, "IsBatteryCharging");
            return result;
        }
    }
}
