using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.RegularExpressions;

namespace XPin
{
    internal static partial class GraphicsProbe
    {
        private static void OnePlus(State s, string app, bool owned)
        {
            if (s["model"] != "PLK110" && s["model"] != "PYB110") return;
            if (owned && s["model"] == "PYB110" && s["firmware"] == "PYB110_17.0.2.302(CN01)" &&
                app == "com.miHoYo.Yuanshen")
            {
                if (s["osr"] == s["pid"] + " 0") s.Resolution = Off;
                if (s["osr"] == s["pid"] + " 1" || s["osr"] == s["pid"] + " 3") s.Resolution = On;
            }
            ulong sequence;
            if (!UInt64.TryParse(s["Sequence"], out sequence) || s["Running"] != "true" ||
                s["CurPolicy"] != s["mCurPolicy"] || s["GameName"] != app || s["CurrPkgName"] != app ||
                s["FrontApp"] != app || s["CurPkgName"] != app) return;
            string raw = s["PloliciesByRate"] == "" ? s["PoliciesByRate"] : s["PloliciesByRate"];
            if (raw.Length > 1024 || !raw.StartsWith("{") || !raw.EndsWith("]}")) return;
            var votes = new Dictionary<int, int>();
            var rates = new HashSet<int>();
            foreach (string entry in raw.Substring(1, raw.Length - 3).Replace(" ", "")
                .Split(new[] { "]," }, StringSplitOptions.None))
            {
                string[] pair = entry.Split(new[] { "=[" }, StringSplitOptions.None);
                int rate = Integer(pair[0]);
                if (pair.Length != 2 || rate < 0 || rate > 480 || !rates.Add(rate)) return;
                if (pair[1] == "") continue;
                foreach (string id in pair[1].Split(','))
                {
                    int key = Integer(id);
                    if (key < 0 || votes.ContainsKey(key)) return;
                    votes[key] = rate;
                }
            }
            int target;
            if (s["CurPolicy"] == "3, POLICY_MEMC" && votes.TryGetValue(3, out target) && target > 0) s.Frame = On;
            if (s["CurPolicy"] == "1, POLICY_SYSTEM" && !votes.ContainsKey(3) && votes.TryGetValue(1, out target) &&
                target > 0 && Integer(s["assistant"]) > 0) s.Frame = Off;
        }

        private static void Redmi(State s, string app)
        {
            string[] session = s["d2_session"].Split(' ');
            double stamp;
            long now;
            if (session.Length != 6 || session[0] != app || session[1] != s["pid"] || session[3] == session[4] ||
                session.Skip(2).Take(3).Any(n => !Regex.IsMatch(n, @"^[1-9][0-9]*$")) ||
                !Int64.TryParse(s["d2_clock"], out now) ||
                !Double.TryParse(session[5], NumberStyles.Float, CultureInfo.InvariantCulture, out stamp) ||
                !(stamp > 0 && stamp < now)) return;
            string policy = s["d2_policy"];
            if (!new[] { "fiAndsr", "frameInsert", "sr", "off" }.Contains(policy)) return;
            bool memc = policy == "fiAndsr" || policy == "frameInsert";
            bool sr = policy == "fiAndsr" || policy == "sr";
            string cmd = s["d2_command"];
            if (cmd == "SceneID:0000")
            {
                if (memc || sr) return;
            }
            else if (cmd != "")
            {
                var fields = new Dictionary<string, string>();
                foreach (string field in cmd.Split(','))
                {
                    string[] pair = field.Split(':');
                    if (pair.Length != 2 || pair[0] == "" || pair[1] == "" || fields.ContainsKey(pair[0])) return;
                    fields.Add(pair[0], pair[1]);
                }
                if (new[] { "Category", "MEMC", "LDSR", "InputFPS", "TargetFPS" }.Any(key => !fields.ContainsKey(key)) ||
                    fields["Category"] != "0" || fields["MEMC"] != (memc ? "1" : "0") || fields["LDSR"] != (sr ? "1" : "0")) return;
                int input = Integer(fields["InputFPS"]), output = Integer(fields["TargetFPS"]);
                if (memc ? input <= 0 || input >= output || output > 480 : input != 0 || output != 0) return;
            }
            if (s["d2_frc"] == (memc ? "1" : "0") && s["d2_memc"] == s["d2_frc"]) s.Frame = memc ? On : Off;
            s.Resolution = sr ? On : Off;
        }

        private static void Vivo(State s, string app, string chip, bool color)
        {
            string pid = s["pid"];
            string[] mode = s["gamecube_frame_interpolation"].Split(':');
            bool bound = mode.Length == 5 && mode[2] == pid;
            string scene = s["sdk_game_scene"];
            bool matches = scene.StartsWith(app + "_" + pid + "_", StringComparison.Ordinal);
            if (s["current_game_package"] != app || (!bound && !matches) || (scene != "" && !matches)) return;
            string[] request = s["vivo_rms_active_request_reason"].Split('|');
            string controller = request[0];
            if (chip == "Q4" && color && controller == "GPU_MEMC") return;
            int rate = request.Length == 2 ? Integer(request[1]) : 0;
            string handoff = s["gpu_memc_switch_to_ic_memc"], gpu = s["gpu_memc_frame_rate"], nova = s["nova_memc_status"];
            string prefix = app + "_0_" + pid + "_";
            bool idle = gpu == prefix + "0_-1_-1_-1";
            bool switching = handoff != "" && handoff != "null" && handoff != "0";
            string route = "";
            if (bound && rate > 0 && rate <= 480)
            {
                int method = Integer(mode[1]), input = Integer(mode[3]), output = Integer(mode[4]);
                bool disabled = mode[0] == "0" && method == -1 && input == 0 && output == 0 &&
                    nova == "0" && controller == "gameSdk:" + app;
                bool active = mode[0] == "1" && method >= 0 && input > 0 && input < output && output <= 480;
                bool novaOn = controller == "NovaMemcDisplayEnhancegame_memc_start" && nova == "1" && rate == output;
                if (chip == "Q2" && (handoff == "1_0_0_0_0" || handoff == "0_0_0_0_0" || controller == "GPU_MEMC"))
                {
                    string preset = s["q2_preset"];
                    if (matches && disabled && idle && preset == "0" && handoff == "1_0_0_0_0") s.Frame = Off;
                    if (matches && active && method == 3)
                    {
                        if (novaOn && idle && preset == "3" && handoff == "1_0_0_0_0") route = "peak";
                        if (controller == "GPU_MEMC" && nova == "0" && handoff == "0_0_0_0_0")
                        {
                            string link = s["gamecube_frame_interpolation_for_sr"];
                            string[] f = link.Split(':');
                            if (s["q2_sr"] == "2" && (preset == "3" || preset == "4") && f.Length == 5 &&
                                f[0] == "1" && f[1] == "3" && f[2] == pid && Integer(f[3]) > 0 && Integer(f[3]) < Integer(f[4]) &&
                                Integer(f[4]) <= rate && gpu == prefix + "3_" + f[3] + "_" + f[4] + "_" + rate) route = "linked";
                            if (preset == "4" && s["q2_sr"] != "2" && link == "0:3:" + pid + ":0:0" && output <= rate &&
                                gpu == prefix + "2_" + input + "_" + output + "_" + rate) route = "efficient";
                        }
                        if (route != "") s.Frame = On;
                    }
                }
                else if (disabled && !switching && (gpu == "" || gpu == "null" || idle)) s.Frame = Off;
                else if (active)
                {
                    if (novaOn || (controller == "PicassoUsecaseController-picasso_memc_on" && nova == "1"))
                        s.Frame = On;
                    if ((controller == "gpu_memc_start" || controller == "gpu_memc_on") && nova == "0" && !switching &&
                        gpu.StartsWith(prefix + "1_", StringComparison.Ordinal))
                    {
                        string[] fields = gpu.Substring(prefix.Length + 2).Split('_');
                        if (fields.Length == 3 && Integer(fields[0]) > 0 && Integer(fields[0]) < rate &&
                            Integer(fields[1]) == rate && Integer(fields[2]) >= 0) s.Frame = On;
                    }
                    if (chip == "Q4" && controller == "GPU_MEMC" && app == "com.miHoYo.Yuanshen" &&
                        method == 3 && nova == "0" && !switching && rate == output &&
                        gpu == prefix + "1_" + input + "_" + output + "_" + rate) route = "Q4GPU";
                }
            }
            string config = s["gamecube_super_resolution"], vivo = s["vivo_sr_status"], ns = s["nova_sr_status"];
            string linked = s["gamecube_frame_interpolation_for_sr"];
            bool inactive = s["vsr_value_from_gamecube"] == "0" && linked == "0:-1:0:0:0";
            bool enabled = config == "1:" + pid || config == "2:" + pid;
            if (chip == "Q3" || chip == "Q4")
            {
                if (vivo == "2" && enabled) s.Resolution = On;
                if (inactive && (ns == "" || ns == "0") && ((config == "0:" + pid && vivo == "0") ||
                    (config == "0:0" && (vivo == "" || vivo == "0")))) s.Resolution = Off;
                if (route == "Q4GPU" && s.Resolution == Off) s.Frame = On;
            }
            else if (chip == "Q2" && s["q2_sr"] != "")
            {
                if (ns != "0" || s["vsr_value_from_gamecube"] != "0" || s["q2_vsr_conflict"] == "1" ||
                    (config != "" && config != "0:" + pid && config != "0:0")) return;
                string level = s["q2_sr"], format = s["q2_format"];
                bool idleLink = linked == "0:3:" + pid + ":0:0";
                if (level == "0" && vivo == "0" && idleLink && (format == "" || format == "0")) s.Resolution = Off;
                if (level == "1" && idleLink && ((vivo == "0" && format == "135" && route == "peak") ||
                    (vivo == "2" && format != "450" && Integer(format) > 0))) s.Resolution = On;
                if (level == "2" && vivo == "0" && route == "linked" && format != "135" &&
                    format != "646" && Integer(format) > 0) s.Resolution = On;
            }
            else
            {
                bool unset = config == "" || config == "null";
                if ((ns == "1" || vivo == "1") && (enabled || unset)) s.Resolution = On;
                if (ns == "0" && vivo == "0" && inactive && (unset || config == "0:0" || config == "0:" + pid))
                    s.Resolution = Off;
            }
        }
    }
}
