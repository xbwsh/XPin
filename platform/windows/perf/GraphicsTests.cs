using System;
using System.Linq;

namespace XPin
{
    internal static partial class GraphicsProbe
    {
        private static State Example(string app, string data, string profile)
        {
            var state = new State("pid=321\n" + data);
            state.Evaluate(app, profile, null);
            return state;
        }

        public static void SelfTest()
        {
            foreach (string chip in new[] { "", "OnePlus", "Q2", "Q3", "Q4", "HONOR", "D2" })
            {
                string query = Query("com.game", chip);
                PerfSampler.Check(!new[] { "settings put", "setprop", "su ", "logcat -c", "\\#(", "\r" }.Any(query.Contains),
                    "read-only graphics probe " + chip);
            }
            bool rejected = false;
            try { Query("game;echo x", "OnePlus"); }
            catch (ArgumentException) { rejected = true; }
            PerfSampler.Check(rejected && Pixels("16385x1080") == Unknown && Pixels("0x1080") == Unknown,
                "graphics command and resolution validation");
            const string app = "com.game";
            const string layer = "appLayer=1378684502016 game 1920x1080 SurfaceView[com.game/.Main](BLAST)#32\n";
            const string one = "model=PLK110\nRunning=true\nGameName=com.game\nCurrPkgName=com.game\n" +
                "CurPkgName=com.game\nFrontApp=com.game\nmCurPolicy=3, POLICY_MEMC\nCurPolicy=3, POLICY_MEMC\n" +
                "Sequence=42\nPloliciesByRate={0=[], 60=[], 120=[3]}\n";
            State onePlus = Example(app, one + layer, "OnePlus");
            PerfSampler.Check(onePlus.Frame == On && onePlus.Size == "1920 × 1080" &&
                Example(app, one.Replace("120=[3]", "120=[]"), "OnePlus").Frame == Unknown &&
                Example(app, layer.Replace("1378684502016", "2"), "").Size == Unknown &&
                Example(app, layer + layer.Replace("#32", "#33"), "").Size == Unknown, "VRR and visible layer ownership");
            const string vivo = "current_game_package=com.game\nsdk_game_scene=com.game_321_1\n" +
                "gamecube_frame_interpolation=1:3:321:60:120\nnova_memc_status=1\n" +
                "vivo_rms_active_request_reason=PicassoUsecaseController-picasso_memc_on|120\n" +
                "gamecube_super_resolution=1:321\nvivo_sr_status=2\n";
            State picasso = Example(app, vivo, "Q3");
            PerfSampler.Check(picasso.Frame == On && picasso.Resolution == On &&
                Example(app, vivo.Replace("_321_", "_7_"), "Q4").Frame == Unknown &&
                Example(app, vivo.Replace("resolution=1:321", "resolution=1:42"), "Q3").Resolution == Unknown &&
                new State("brand=vivo\ndpic=iQOO0301_DPIC1.0_Q3.0").Profile() == "Q3", "Picasso PID and scene");
            const string q2 = "current_game_package=com.game\nsdk_game_scene=com.game_321_1\n" +
                "gamecube_frame_interpolation=1:3:321:72:144\nnova_memc_status=1\n" +
                "vivo_rms_active_request_reason=NovaMemcDisplayEnhancegame_memc_start|144\n" +
                "gamecube_frame_interpolation_for_sr=0:3:321:0:0\ngpu_memc_frame_rate=com.game_0_321_0_-1_-1_-1\n" +
                "gpu_memc_switch_to_ic_memc=1_0_0_0_0\nq2_preset=3\nq2_sr=1\nq2_format=135\n" +
                "nova_sr_status=0\nvivo_sr_status=0\nvsr_value_from_gamecube=0\n";
            State nova = Example(app, q2, "Q2");
            PerfSampler.Check(nova.Frame == On && nova.Resolution == On &&
                Example(app, q2 + "q2_vsr_conflict=1", "Q2").Resolution == Unknown, "Q2 live VSR");
            const string redmi = "d2_session=com.game 321 300 42 43 99.7\nd2_policy=fiAndsr\nd2_clock=100\nd2_frc=1\nd2_memc=1\n";
            State d2 = Example(app, redmi + layer, "D2");
            PerfSampler.Check(d2.Frame == On && d2.Resolution == On &&
                Example(app, redmi + layer + "d2_command=SceneID:0000", "D2").Frame == Unknown, "D2 contradictory strategy");
            const string game = "com.tencent.tmgp.sgame";
            string honor = layer.Replace(app, game) + "honor=AAK-AN00 321 0";
            PerfSampler.Check(Example(game, honor, "HONOR").Frame == Off &&
                Example(game, honor.Replace("321 0", "325 0"), "HONOR").Frame == Unknown, "HONOR game binding");
        }
    }
}
