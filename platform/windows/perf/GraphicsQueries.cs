namespace XPin
{
    internal static partial class GraphicsProbe
    {
        // Equivalent to the on-device filters in GraphicsEnhancement.swift,
        // Q2Graphics.swift, OnePlusGraphics.swift, HonorGraphics.swift and
        // RedmiGraphics.swift. Only the matching process' runtime state crosses ADB.
        private const string SystemKeys = "^(current_game_package|gamecube_frame_interpolation|gamecube_frame_interpolation_for_sr|nova_memc_status|nova_sr_status|vivo_sr_status|sdk_game_scene)=";

        private const string ClockFilter = @"now=$(date +%s)
read up rest < /proc/uptime
hz=$(getconf CLK_TCK 2>/dev/null)
born=$(awk '{sub(/^.*\) /,"""");print $20}' /proc/""$pid""/stat 2>/dev/null)
start=$(awk -v now=""$now"" -v up=""$up"" -v hz=""$hz"" -v born=""$born"" 'BEGIN {
  if (hz+0>0 && born+0>0 && up+0>=born/hz) printf ""%.3f"", now-up+born/hz
}')
[ -n ""$start"" ] || exit 0";

        private const string HonorFilter = @"[ ""$brand"" = HONOR ] && [ ""$app"" = com.tencent.tmgp.sgame ] &&
  [ ""$(getprop ro.product.model)"" = AAK-AN00 ] &&
  [ ""$(getprop ro.build.version.release)"" = 17 ] &&
  [ ""$(getprop sys.aps.game.pkgname)"" = ""$app"" ] || exit 0
svc=$(pidof AGPService 2>/dev/null)
case ""$svc"" in ''|*[!0-9]*) exit 0 ;; esac
" + ClockFilter + @"
result=$(logcat -b main -b system -d -v epoch --pid=""$svc"" -T ""$((now-9)).000"" AGPService:D '*:S' 2>/dev/null |
  awk -v p=""$svc"" -v a=""$app"" -v start=""$start"" -v now=""$now"" '
  $2!=p || $5!=""AGPService:"" || $1<start || $1<now-8 || $1>now+1 {next}
  $6==""GameDynamicSwitchManager-SetSurperFrameStatus:"" || index($6,""UpdateV2GTXSuperFrameSwitchState"") {
    step=0; next
  }
  $6==""SolutionManager-doFrameDecision:"" {
    step=0
    if ($7==""pkg"" && $8==a "","" && $9==""GameMode"" && $10==""2,"" && $11==""superRender"" &&
        $13==""superFrame"" && ($14==""0,"" || $14==""2,"") && $15==""iris"" && $16==""0,"") {
      state=substr($14,1,1); thread=$3; when=$1; step=1
    }
    next
  }
  $6==""AddFrameController:"" && ($7==""SolutionName:"" || $7==""enableMode"") {
    if ($3!=thread || $1<when || $1-when>0.2) step=0
    else if (step==1 && $7==""SolutionName:"" && $8==""0,"" && $9==""enable"" && $10==""is"" && $11==""0"") step=2
    else if (step==2 && $7==""enableMode"" && $8==""is:"" && $9==""0"") step=3
    else step=0
  }
  END { if (step==3) print state }')
[ -n ""$result"" ] && [ ""$(pidof AGPService 2>/dev/null)"" = ""$svc"" ] &&
  [ ""$(pidof ""$app"" 2>/dev/null)"" = ""$pid"" ] && [ ""$(getprop sys.aps.game.pkgname)"" = ""$app"" ] &&
  echo ""honor=AAK-AN00 $pid $result""";

        private const string OnePlusFilter = @"[ ""$brand"" = OnePlus ] || exit 0
model=$(getprop ro.product.model)
echo ""model=$model""
echo ""firmware=$(getprop ro.build.display.id)""
dumpsys -t 2 oplus_vrr_service 2>/dev/null | awk '
  $1==""CurrPkgName:"" || $1==""FrontApp:"" || $1==""CurPkgName:"" ||
  $1==""GameName:"" || $1==""Running:"" || $1==""Sequence:"" ||
  $1==""mCurPolicy:"" || $1==""CurPolicy:"" || $1==""PloliciesByRate:"" || $1==""PoliciesByRate:"" {
    key=$1; sub(/:$/, """", key); sub(/^[^:]+: */, """"); print key ""="" $0
  }'
ps -T -p ""$pid"" -o PID,TID,COMM 2>/dev/null | awk -v p=""$pid"" '
  $1==p && ($3==""[GameAssistant0]"" || $3==""GameAssistant0"") {print ""assistant="" $2}'
if [ ""$model"" = PYB110 ] && [ ""$app"" = com.miHoYo.Yuanshen ]; then (
" + OsrFilter + @"
); fi";

        private const string OsrFilter = @"" + ClockFilter + @"
result=$(logcat -b main -d -v epoch --pid=""$pid"" colorx:D '*:S' 2>/dev/null |
  awk -v p=""$pid"" -v a=""$app"" -v start=""$start"" -v now=""$now"" '
  $2!=p || $5!=""colorx"" || $6!="":"" || $1<start || $1>now+1 {next}
  $7==""[sr]"" && $10==""OSR"" {
    state=""""
    if ($11==""["" a ""]"") request=$12
    else request=""invalid""
    next
  }
  $7==""[OSR3D]"" && $8 ~ /^\[/ {
    if ($4!=""I"" || NF!=14 || $9!~/^[01],$/ || $10!~/^[01],$/ || $12!=""3,"" || $13!=""1,"" || $14!=""0]"") {
      state=""""; next
    }
    level=""""
    if ($8==""[0,"" && $11==""0,"" && (request=="""" || request==""[0]"")) level=""0""
    if ($8==""[193,"" && $11==""1,"" && (request=="""" || request==""[110]"")) level=""1""
    if ($8==""[1,"" && $11==""3,"" && (request=="""" || request==""[130]"" || request==""[230]"")) level=""3""
    stamp=$1; state=level
  }
  END {if (state!="""" && stamp>=now-15) print state}')
[ -n ""$result"" ] && [ ""$(pidof ""$app"" 2>/dev/null)"" = ""$pid"" ] && echo ""osr=$pid $result""";

        private const string Q2Filter = @"awk -v a=""$app"" '
  /" + SystemKeys + @"/ {print; next}
  /^key_(frame_interpolation|super_resolution)_ecosystem=/ {
    key=($0~/^key_frame_/ ? ""q2_preset"" : ""q2_sr"")
    n=split($0,arr,/[{}]/); prefix=""\""pkg\"":\"""" a ""\"",\""switchState\"":""
    for (i=1;i<=n;i++) if (index(arr[i],prefix)==1) {
      v=substr(arr[i],length(prefix)+1)
      if (v~/^[0-9]+$/) print key ""="" v
    }
  }'";

        private const string Q2State = @"fmt=$(getprop sys.game.vsr.vsr_output_format 2>/dev/null)
case ""$fmt"" in ''|*[!0-9]*) ;; *) printf 'q2_format=%s\n' ""$fmt"" ;; esac
if [ ""$app"" = com.miHoYo.Yuanshen ] && [ ""$fmt"" -gt 0 ] 2>/dev/null; then (
  " + ClockFilter + @"
  logcat -b main -d -v epoch --pid=""$pid"" -T ""$((now-12)).000"" 'HookFramework(VK):I' '*:S' 2>/dev/null |
    awk -v p=""$pid"" -v start=""$start"" -v now=""$now"" -v fmt=""$fmt"" '
      $2==p && $1+0>=start && $1+0<=now+1 && $5==""HookFramework(VK):"" && $4==""I"" {
        if ($6==""VSREnabledListener::onVSRVulkanEnabled:"") conflict=($7!=""enabled="" fmt)
        if ($6==""updateValues:"" && $7~/^gVSRValue=/ && $7!=""gVSRValue="" fmt "","") conflict=1
      }
      END {if (conflict) print ""q2_vsr_conflict=1""}'
); fi";

        private const string RedmiFilter = @"set -o pipefail
[ ""$brand"" = Xiaomi ] && [ ""$(getprop ro.product.model)"" = 25102RKBEC ] &&
  [ ""$(getprop ro.product.device)"" = myron ] || exit 0
" + ClockFilter + @"
policy=$(dumpsys -t 1 xiaomi.joyose 2>/dev/null | awk -v app=""$app"" '" + StrategyFilter + @"') || exit 0
stamp=${policy% *}
case ""$stamp"" in ''|*[!0-9T:.-]*) exit 0 ;; esac
sec=$(date -d ""${stamp%.*}"" +%s 2>/dev/null) || exit 0
event=""$sec.${stamp##*.}""
awk -v e=""$event"" -v start=""$start"" -v now=""$now"" 'BEGIN{exit !(e+0>=start+0 && e+0<now)}' || exit 0
hal=$(pidof vendor.xiaomi.hardware.displayfeature_aidl-service)
client=$(pidof com.novatek.novavis)
frc=$(settings --user current get global gamebooster_frc_switch_cross_process 2>/dev/null)
from=$sec

data=$(logcat -b main -d -v epoch -T ""$from.000"" FrameMaster-DualDpuHandler:D NVTICController:I \
  VisdisplaySetting_AIDLClient:I '*:S' 2>/dev/null |
  awk -v hal=""$hal"" -v client=""$client"" -v event=""$event"" -v now=""$now"" '" + TelemetryFilter + @"') || exit 0
[ ""$(pidof ""$app"" 2>/dev/null)"" = ""$pid"" ] || exit 0
printf 'd2_session=%s %s %s %s %s %s\nd2_policy=%s\nd2_clock=%s\nd2_frc=%s\n%s\n' \
  ""$app"" ""$pid"" ""$born"" ""$hal"" ""$client"" ""$event"" ""${policy#* }"" ""$now"" ""$frc"" ""$data""";

        private const string StrategyFilter = @"$1==""The"" && $2==""GameBoosterRecord"" && $3==""packageName"" && $4==""is"" {record=($5==app)}
$1==""SmallWindows:"" && $2==""ForePkgName:"" {front=($3==app && $5==""IsGameForeground:"" && $6==""true,"")}
/^joyose local log start:/ {inside=1; next}
/^joyose local log end/ {inside=0; done=1; next}
!inside {next}
$3==""onGameForeground:"" || $3==""onGameBackground:"" {
  owner=($3==""onGameForeground:"" && $4==app); policy=""""; next
}
$3~/^SmartPhoneTag_/ && $4==""Current"" && $5~/^game/ {
  policy=""""; stamp=$1
  if ($6!=app "","" || $8!=""strategy"" || $9!=""is"") next
  if ($7==""running"") {
    if (NF==10 && ($10==""fiAndsr"" || $10==""frameInsert"")) policy=$10
    if (NF==11 && $10==""super"" && $11==""resolution"") policy=""sr""
  }
  if ($7==""stopping"" && $(NF-1)==""with"" && $NF==""bypass"" &&
      ((NF==12 && ($10==""fiAndsr"" || $10==""frameInsert"")) ||
       (NF==13 && $10==""super"" && $11==""resolution""))) policy=""off""
}
END {if (done && record && front && owner && policy!="""") print stamp, policy}";

        private const string TelemetryFilter = @"$1+0<event || $1+0>now+1 {next}
$2==hal && $5==""FrameMaster-DualDpuHandler:"" && ($6==""handleGameMemc"" || $6==""sendDualdpuCmd"") {
  last=""invalid""; enabled=""""; mode=""""
  if ($6==""sendDualdpuCmd"" && $7==""featureId"" && $9==""DUALDPU_GAMEMEMC,"" &&
      (($10==""status=0"" && $NF==""cmd=\""SceneID:0000\"""") || ($10==""status=1"" && $NF~/^cmd=""Category:0,/))) {
    tid=$3; request=$NF; ok=0
  } else {
    if ($6==""sendDualdpuCmd"" && $3==tid && ok && $7==request "","" && $8==""ret=0"" &&
        request~/^cmd=""[A-Za-z0-9,:]+""$/) last=substr(request,6,length(request)-6)
    tid=0; ok=0
  }
  next
}
$2==hal && $3==tid && $5==""NVTICController:"" && $6~/^NVTICController_setParameters\(/ {
  ok=($7==""ret"" && $8==""is"" && $9==""(0)""); next
}
$1+0<now-2 {next}
$2==client && $5==""VisdisplaySetting_AIDLClient:"" && $6==""IVisdisplaysrv-AIDL"" && $9==""ID:"" {
  value=($10~/^\([01]\)$/ ? substr($10,2,1) : ""?"")
  if ($7==""getMemcEnable"") enabled=value
  if ($7==""getMemcMode"") mode=value
}
END {
  if (last!="""") print ""d2_command="" last
  if (enabled!="""" && enabled==mode) print ""d2_memc="" enabled
}";
    }
}
