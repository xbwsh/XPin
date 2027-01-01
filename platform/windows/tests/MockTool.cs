using System;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Threading;

// Copied under each CLI name. No command is forwarded to another executable.
static class MockTool
{
    const string UDID = "00008110-00012345067890AB";
    const string Address = "192.168.1.2:5555";

    static int Main(string[] args)
    {
        string tool = Path.GetFileNameWithoutExtension(Assembly.GetExecutingAssembly().Location);
        Console.OutputEncoding = new System.Text.UTF8Encoding(false);
        if (args.Length == 0) return 1;
        // Only DeviceTests opts in. The session fixtures use the original defaults below.
        Guid run;
        if (Guid.TryParse(Environment.GetEnvironmentVariable("XPIN_MOCK_WIFI_RUN"), out run))
            return Wifi(tool, args, run, Environment.GetEnvironmentVariable("XPIN_MOCK_WIFI_CASE"));
        if (args[0] == "slow") { Thread.Sleep(10000); return 0; }
        if (args[0] == "large") { Console.Error.WriteLine(new string('A', 200000)); Console.WriteLine("ok"); return 0; }
        if (args[0] == "echo" && args.Length == 2) { Console.Write(args[1]); return 0; }
        if (tool == "adb")
        {
            if (args.SequenceEqual(new[] { "version" }))
                return Reply("Android Debug Bridge version 1.0.41");
            if (args.SequenceEqual(new[] { "devices", "-l" }))
                return Reply("List of devices attached\nabc device model:pixel transport_id:1");
            if (args.SequenceEqual(new[] { "connect", Address }))
                return Reply("connected to " + Address);
            if (args.SequenceEqual(new[] { "pair", Address }) && Console.ReadLine() == "123456")
                return Reply("Enter pairing code: Successfully paired to " + Address);
        }
        if (tool == "hdc")
        {
            if (args.SequenceEqual(new[] { "list", "targets", "-v" })) return Reply("harmony123 USB Connected hdc");
            if (args.SequenceEqual(new[] { "tconn", Address })) return Reply("Connect OK");
        }
        if (tool == "xpin-ios") return Apple(args, Environment.GetEnvironmentVariable("XPIN_TEST_APPLE"));

        bool android = tool == "adb";
        if ((android || tool == "hdc") && args.Length == 4 && args[0] == (android ? "-s" : "-t")
            && (args[1] == Address || args[1] == (android ? "abc" : "harmony123")) && args[2] == "shell")
        {
            string prefix = (android ? "getprop ro.serialno" : "bm get -u") + "; echo XPIN_DATA_BEGIN; ";
            if (!args[3].StartsWith(prefix)) return 2;
            string command = args[3].Substring(prefix.Length);
            bool changed = command == "changed";
            Console.WriteLine(android ? (changed ? "xyz" : "abc") : new string(changed ? 'b' : 'a', 64));
            Console.WriteLine("XPIN_DATA_BEGIN");
            if (command.Contains("getprop ro.product")) return Reply("Pixel");
            if (command.Contains("param get")) return Reply("Mate");
            if (command == "battery" || changed) return Reply("level: 60");
            if (command.Contains("dumpsys activity")) return Reply("topResumedActivity=ActivityRecord{x u0 org.test.game/.Activity}");
            if (command.Contains("aa dump")) return Reply("bundle name [org.test.game]\nability type [PAGE]\nstate #FOREGROUND");
            if (command == "pm list packages") return Reply("package:org.test.game");
            if (command == "bm dump -a") return Reply("org.test.game");
            if (command.Contains("/proc/stat"))
            {
                long clock = DateTime.UtcNow.Ticks / 100000;
                Console.WriteLine("cpu " + clock + " 0 0 " + (clock * 4) + " 0 0 0 0");
            }
            if (command.Contains("dumpsys battery"))
                return Reply("level: 60\nstatus: 3\nvoltage: 4000\ntemperature: 320\nXPIN_CURRENT=-1000000");
            if (command.Contains("3302") || command.Contains("BatteryService"))
                return Reply("capacity: 60\nchargingStatus: 0\npluggedType: 0\nvoltage: 4000000\nnowCurrent: -1000");
            if (command.Contains("SurfaceFlinger --list")) return Reply("SurfaceView[org.test.game/.Activity]#3");
            if (command.Contains("XPIN_PID")) Console.WriteLine("XPIN_PID\n2\nsurface [Game] NodeId[8589934593]");
            if (command.Contains("XPIN_FRAMES")) Console.WriteLine("XPIN_FRAMES");
            if (command.Contains("--latency") || command.Contains("fps -id"))
            {
                if (!android) Console.WriteLine("surface [Game]:");
                long last = (DateTime.UtcNow.Ticks - 637134336000000000L) / 166667;
                for (long i = last - 127; i <= last; i++)
                {
                    long stamp = i * 16666700;
                    Console.WriteLine(android ? "1 " + stamp + " 2" : "1:" + stamp);
                }
                return 0;
            }
            if (command.Contains("XPIN_PID")) return 0;
        }
        return 99;
    }

    // Share state between invocations of this mock CLI only in the runner's private directory.
    // Every attempt is logged, even an unexpected restart command that the mock rejects.
    static int Wifi(string tool, string[] args, Guid run, string scenario)
    {
        string log = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, run.ToString("N") + ".wifi");
        string command = tool + " " + String.Join(" ", args).Replace('\r', ' ').Replace('\n', ' ');
        bool android = tool == "adb";
        string restart = android ? "adb -t 1 tcpip 5555" : "hdc -t harmony123 tmode port 5555";
        bool started = File.ReadAllLines(log).Contains(restart);
        File.AppendAllText(log, command + "\n");

        if (tool == "xpin-ios") return Apple(args, scenario);
        if (command == "adb version") return Reply("Android Debug Bridge version 1.0.41");
        if (command == "adb mdns services") return Reply("List of discovered mdns services");
        if (command == "adb devices -l")
            return Reply("List of devices attached\nabc device model:pixel transport_id:" +
                (scenario == "changed-transport" ? "17" : "1") +
                (scenario == "listed" ? "\n" + Address + " device model:pixel transport_id:2" : ""));
        if (command == "hdc list targets -v")
            return Reply("harmony123 USB Connected hdc" +
                (scenario == "listed" ? "\n" + Address + " TCP/IP Connected hdc" : ""));

        if (command == restart)
            return Reply(android ? "restarting in TCP mode port: 5555" : "Set device run mode successful.");
        if (command == "adb connect " + Address || command == "hdc tconn " + Address)
        {
            if (scenario == "unauthorized") return Reply(android ? "failed to authenticate to " + Address :
                "[Fail]Connect failed: permission denied");
            if (!started && scenario == "refused")
                return Reply(android ? "failed to connect to '" + Address + "': Connection refused" : "[Fail]Connect failed");
            return Reply(android ? "connected to " + Address : "Connect OK");
        }
        if ((android || tool == "hdc") && args.Length == 4 && args[2] == "shell")
        {
            bool network = args[1] == Address;
            bool usb = android ? (args[0] == "-s" && args[1] == "abc") || (args[0] == "-t" && args[1] == "1")
                               : args[0] == "-t" && args[1] == "harmony123";
            string prefix = (android ? "getprop ro.serialno" : "bm get -u") + "; echo XPIN_DATA_BEGIN; ";
            if ((!network && !usb) || !args[3].StartsWith(prefix)) return 2;
            if (network && scenario == "refused" && !started) return 3;
            bool changed = scenario == (network ? "wrong-network" : "changed-usb");
            Console.WriteLine(android ? (changed ? "xyz" : "abc") : new string(changed ? 'b' : 'a', 64));
            Console.WriteLine("XPIN_DATA_BEGIN");
            string payload = args[3].Substring(prefix.Length);
            if (usb && (android ? payload.Contains("ip -f inet addr show wlan0") : payload.Contains("XPIN_HDC_PORT=")))
            {
                string ip = scenario == "changed-address" ? "192.168.1.3" : "192.168.1.2";
                string wlan = "    inet " + ip + "/24 scope global wlan0";
                return Reply(android ? "XPIN_PORT=5555\nXPIN_TLS=\n" + wlan : wlan + "\nXPIN_HDC_PORT=5555");
            }
            if (payload.Contains("getprop ro.product")) return Reply("Pixel");
            if (payload.Contains("param get")) return Reply("Mate");
        }
        return 99;
    }

    // Only exists under .build/tests. No mock switch or executable override in production.
    static int Apple(string[] args, string scenario)
    {
        if (args.Length < 2 || args[0] != "--ipc") return 2;
        if (args[1] == "scan" && args.Length == 2)
        {
            if (scenario == "offline") return Reply("{\"Error\":\"Apple 服务不可用\"}");
            string note = scenario == "disabled" ? "开发者模式" : scenario == "no-image" ? "开发者映像" :
                scenario == "old" ? "17.4" : scenario == "untrusted" ? "请确认信任这台电脑" :
                scenario == "replaced" ? "设备身份已变化" : "";
            string phone = scenario == "empty" || scenario == "untrusted" || scenario == "replaced" ? "" :
                "{\"Serial\":\"" + UDID + "\",\"Usb\":true,\"Wifi\":true,\"Name\":\"ApplePhone\"}";
            string notice = note == "" ? "" : "\"iOS · " + note + "\"";
            return Reply("{\"Phones\":[" + phone + "],\"Notices\":[" + notice + "]}");
        }
        if (args.Length < 4 || args[2] != UDID || (args[3] != "USB" && args[3] != "Network")) return 2;
        if (scenario == "untrusted") return Reply("{\"Error\":\"请确认信任这台电脑\"}");
        if (scenario == "replaced") return Reply("{\"Error\":\"设备身份已变化\"}");
        switch (args[1])
        {
            case "info": return Reply("{\"Name\":\"ApplePhone\"}");
            case "wifi":
                if (args[3] != "USB" || args.Length != 4) return 2;
                if (scenario == "no-apple-network") return Reply("{\"Error\":\"请启用 Wi-Fi 同步\"}");
                string serial = scenario == "wrong-apple" ? "00008110-00012345067890CD" : UDID;
                return Reply("{\"Name\":\"ApplePhone\",\"Serial\":\"" + serial + "\"}");
            case "prepare": return Reply("{\"Ready\":true}");
            case "apps": return Reply("{\"Apps\":[\"com.example.game\",\"--invalid\"]}");
            case "charge":
                Reply("{\"Ready\":true}");
                int level = 60;
                string line;
                while ((line = Console.ReadLine()) != null && line.TrimStart('\ufeff') == "read")
                    Reply("{\"Battery\":" + (++level) + ",\"Charging\":true,\"External\":true}");
                return 0;
            case "sample":
                if (args.Length != 5 || args[4] != "com.example.game") return 2;
                Reply("{\"Status\":\"正在恢复采集通道\"}");
                Reply("{\"DeviceSeconds\":1,\"Cpu\":24,\"Fps\":50,\"Battery\":61,\"Temperature\":31,\"Power\":3.8,\"FrameMs\":[" +
                      String.Join(",", Enumerable.Repeat("20", 50)) + "]}");
                Console.ReadLine();
                return 0;
            default: return 2;
        }
    }

    static int Reply(string message)
    {
        Console.WriteLine(message);
        return 0;
    }
}
