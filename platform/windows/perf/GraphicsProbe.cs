using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;

namespace XPin
{
    // One user-initiated observation. Never mix device refresh rates, game
    // presets or enhancement status into the measured frame statistics.
    internal static partial class GraphicsProbe
    {
        private const string Unknown = "未知", On = "已开启", Off = "未开启";
        private const string Identity = @"echo brand=$(getprop ro.product.manufacturer)
echo code=$(getprop ro.product.model)
echo market=$(getprop ro.product.marketname)
echo vivo=$(getprop ro.vivo.market.name)
echo dpic=$(getprop persist.vivo.displayic.ver)
wm size 2>/dev/null; true";

        private const string Focus = @"focus=$(dumpsys -t 2 activity activities 2>/dev/null | awk '/topResumedActivity=|mResumedActivity:|ResumedActivity:/ && index($0,""/"") {print; exit}')
[ -n ""$focus"" ] || focus=$(dumpsys -t 1 window windows 2>/dev/null | awk '/mCurrentFocus=|mFocusedApp=/ && index($0,""/"") {print; exit}')
case ""$focus"" in *"" $app/""*) ;; *) exit 0 ;; esac
";
        private const string Visible = @"dumpsys -t 2 SurfaceFlinger 2>/dev/null | awk -v app=""$app"" '
/^ *Layer \[[0-9]+\] / {
  name=""""
  if (index($0,app) && index($0,""SurfaceView"")) {
    name=$0; sub(/^ *Layer \[[0-9]+\] /,"""",name)
  }
  next
}
name!="""" && $1==""visible"" && $3~/^buffer=[0-9]+$/ {buf[name]=substr($3,8)}
name!="""" && index($0,""nameFlags="") && /Picasso/ {role[name]=($0~/PicassoColorSync/ ? ""color"" : ""skip"")}
name!="""" && match($0,/(activeBuffer|bufferSize)=[[]?[0-9]+x[0-9]+/) {
  size=substr($0,RSTART,RLENGTH); sub(/^[^0-9]+/,"""",size)
  if (dim[name]!="""" && dim[name]!=size) size=""unknown""
  dim[name]=size
}
END {
  for(n in buf) if(role[n]!=""skip"")
    print ""appLayer="" buf[n], (role[n]==""color"" ? ""color"" : ""game""), (dim[n]?dim[n]:""-""), n
}'";

        private static string Vendor(string profile)
        {
            switch (profile)
            {
                case "OnePlus": return OnePlusFilter;
                case "HONOR": return HonorFilter;
                case "D2": return RedmiFilter;
                case "": return "true";
            }
            return @"state=$(settings --user current list system 2>/dev/null | " +
                (profile == "Q2" ? Q2Filter : "grep -E '" + SystemKeys + "'") + @")
printf '%s\n' ""$state"" | grep -Fxq ""current_game_package=$app"" || exit 0
printf '%s\n' ""$state""
settings --user current list secure 2>/dev/null | grep -E '^(gamecube_super_resolution|vivo_rms_active_request_reason)='
settings list global 2>/dev/null | grep -E '^(vsr_value_from_gamecube|gpu_memc_frame_rate|gpu_memc_switch_to_ic_memc)='
" + (profile == "Q2" ? Q2State : "");
        }

        private static string Query(string app, string profile)
        {
            if (String.IsNullOrEmpty(app) || app.Length > 255 ||
                !Regex.IsMatch(app, @"\A[A-Za-z][A-Za-z0-9_]*(?:\.[A-Za-z0-9_]+)*\z"))
                throw new ArgumentException("请先选择有效的应用包名。");
            // Some vendor commands exit when unsupported. Run those inside a
            // subshell so a missing switch cannot suppress display diagnostics.
            return ("app=" + FrameFeed.Quote(app) + "\nbrand=$(getprop ro.product.manufacturer)\n" + Focus +
                @"pid=$(pidof ""$app"" 2>/dev/null)
case ""$pid"" in ''|*[!0-9]*) exit 0 ;; esac
(
" + Vendor(profile) + "\n)\n" + Visible + "\n" + Focus +
                @"[ ""$(pidof ""$app"" 2>/dev/null)"" = ""$pid"" ] && printf 'pid=%s\n' ""$pid""
true").Replace("\r", "");
        }

        private static int Integer(string value)
        {
            int n;
            return Int32.TryParse(value, NumberStyles.Integer, CultureInfo.InvariantCulture, out n) ? n : -2;
        }

        private static string Pixels(string value)
        {
            Match m = Regex.Match(value, @"^([0-9]{1,5})x([0-9]{1,5})$");
            if (!m.Success) return Unknown;
            int w = Integer(m.Groups[1].Value), h = Integer(m.Groups[2].Value);
            return w > 0 && h > 0 && w <= 16384 && h <= 16384 ? w + " × " + h : Unknown;
        }

        private sealed class State
        {
            private readonly Dictionary<string, string> values = new Dictionary<string, string>();
            private readonly List<string> layers = new List<string>();
            public string Frame = Unknown, Resolution = Unknown, Size = Unknown, Source = "";
            public bool Valid = true;
            public string this[string key] { get { string v; return values.TryGetValue(key, out v) ? v : ""; } }
            public State(string output)
            {
                foreach (string line in output.Replace("\r", "").Split('\n'))
                {
                    int split = line.IndexOf('=');
                    if (split < 1) continue;
                    string key = line.Substring(0, split), value = line.Substring(split + 1).Trim();
                    if (key == "appLayer") layers.Add(value);
                    else if (values.ContainsKey(key)) Valid = false;
                    else values[key] = value;
                }
            }
            public string Profile()
            {
                if (!Valid) return "";
                string model = this["code"];
                if (this["brand"] == "OnePlus" && (model == "PLK110" || model == "PYB110")) return "OnePlus";
                if (this["brand"] == "HONOR" && model == "AAK-AN00") return "HONOR";
                if (this["brand"] == "Xiaomi" && model == "25102RKBEC") return "D2";
                string brand = this["brand"].ToLowerInvariant();
                if (brand != "iqoo" && brand != "vivo") return "";
                Match chip = Regex.Match(this["dpic"], @"^iQOO[0-9]+_DPIC[0-9]+\.[0-9]+_(Q[234])\.0$");
                if (chip.Success) return chip.Groups[1].Value;
                if (this["dpic"] == "")
                {
                    string label = this["market"] == "" ? this["vivo"] : this["market"];
                    if (model == "V2408A" && label == "iQOO 13") return "Q2";
                    if (model == "V2546A" && label == "iQOO 15 Ultra") return "Q3";
                    if (model == "V2606A" && label == "iQOO 16") return "Q4";
                }
                return "vivo";
            }

            public void Evaluate(string app, string profile, string manual)
            {
                int pid = Integer(this["pid"]);
                if (!Valid || pid <= 0) return;
                var visible = new Dictionary<string, string>();
                bool color = false;
                foreach (string item in layers)
                {
                    string[] fields = item.Split(new[] { ' ' }, 4);
                    ulong buffer;
                    if (fields.Length != 4 || !UInt64.TryParse(fields[0], out buffer) || buffer >> 32 != (ulong)pid) continue;
                    string name = fields[3];
                    if (!name.Contains("SurfaceView") || !Regex.IsMatch(name, @"#[0-9]+$") ||
                        !FrameFeed.AndroidLayers(name, app).Contains(name)) continue;
                    if (fields[1] == "color") color = true;
                    if (fields[1] == "game" && (String.IsNullOrEmpty(manual) || manual == name))
                        visible[name] = Pixels(fields[2]);
                }
                bool owned = visible.Count == 1 && !color;
                if (owned) Size = visible.Values.Single();
                if (profile == "") return;
                if (profile == "OnePlus")
                {
                    Source = "oplus_vrr_service / ColorX";
                    OnePlus(this, app, owned);
                }
                else if (profile == "HONOR")
                {
                    Source = "AGPService";
                    if (app != "com.tencent.tmgp.sgame" || !owned) return;
                    string prefix = "AAK-AN00 " + pid + " ";
                    if (this["honor"] == prefix + "2") Frame = On;
                    if (this["honor"] == prefix + "0") Frame = Off;
                }
                else if (profile == "D2")
                {
                    Source = "Joyose / FrameMaster";
                    if (owned) Redmi(this, app);
                }
                else
                {
                    Source = "GameCube / RMS";
                    Vivo(this, app, profile, color);
                }
            }
        }

        public static string Inspect(Device device, string package, CancellationToken token)
        {
            if (device.Platform != "Android") return "图形增强诊断仅支持 Android。";
            string hardware = Tools.Shell(device, Identity.Replace("\r", ""), token);
            var meta = new State(hardware);
            string profile = meta.Profile();
            string app = String.IsNullOrWhiteSpace(package) ? PerfSampler.Foreground(device, token) : package.Trim();
            var report = new StringBuilder();
            report.AppendLine(meta["brand"] + "  " + meta["code"] + (profile == "" ? "" : "  ·  " + profile));
            report.AppendLine("屏幕物理尺寸    " + Pixels(Regex.Match(hardware, @"Physical size:\s*(\d+x\d+)").Groups[1].Value) + "    (wm size)");
            Match over = Regex.Match(hardware, @"Override size:\s*(\d+x\d+)");
            if (over.Success) report.AppendLine("系统覆盖尺寸    " + Pixels(over.Groups[1].Value));
            if (String.IsNullOrWhiteSpace(app)) return report + "\n未识别到前台应用，请手动选择包名。";
            string result = Tools.Shell(device, Query(app, profile), token, 11000);
            var state = new State(result);
            report.AppendLine("\n" + app);
            if (!state.Valid || Integer(state["pid"]) <= 0)
                return report + "前台应用、进程或图层状态无法确认，请保持目标应用在前台并重试。";
            state.Evaluate(app, profile, device.Layer);
            report.AppendLine("应用缓冲区    " + state.Size + "    (SurfaceFlinger)");
            report.AppendLine("插帧    " + state.Frame + "        超分    " + state.Resolution);
            report.AppendLine(state.Source == "" ? "该机型暂无适用的增强状态检测规则。" : "状态来源    " + state.Source);
            return report + "\n尺寸以像素为单位。缓冲区尺寸不能确定游戏内部渲染分辨率。未知表示缺少可核实的实时信号。";
        }
    }
}
