using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using XPin;

// The only network traffic in these tests is a loopback ADB version check.
sealed class MockServer : IDisposable
{
    readonly TcpListener listener = new TcpListener(IPAddress.Loopback, 0);
    readonly Thread worker;
    volatile bool done;
    public volatile int Version = 41;

    public MockServer()
    {
        listener.Start();
        Environment.SetEnvironmentVariable("ADB_SERVER_SOCKET", null);
        Environment.SetEnvironmentVariable("ANDROID_ADB_SERVER_ADDRESS", "127.0.0.1");
        Environment.SetEnvironmentVariable("ANDROID_ADB_SERVER_PORT", ((IPEndPoint)listener.LocalEndpoint).Port.ToString());
        worker = new Thread(Serve) { IsBackground = true };
        worker.Start();
    }

    void Serve()
    {
        try
        {
            while (!done)
            {
                using (var client = listener.AcceptTcpClient())
                using (var stream = client.GetStream())
                {
                    stream.ReadTimeout = 3000;
                    var data = new byte[16];
                    int offset = 0;
                    while (offset < data.Length)
                    {
                        int length = stream.Read(data, offset, data.Length - offset);
                        if (length == 0) break;
                        offset += length;
                    }
                    if (Encoding.ASCII.GetString(data) != "000chost:version") throw new Exception("Unexpected ADB request");
                    byte[] response = Encoding.ASCII.GetBytes("OKAY0004" + Version.ToString("x4"));
                    stream.Write(response, 0, response.Length);
                }
            }
        }
        catch (SocketException) { if (!done) throw; }
        catch (ObjectDisposedException) { if (!done) throw; }
    }

    public void Dispose()
    {
        done = true;
        listener.Stop();
        worker.Join(3000);
    }
}

static class DeviceTests
{
    static readonly CancellationToken Token = CancellationToken.None;
    const string Address = "192.168.1.2:5555";

    static void Check(bool passed, string title)
    {
        if (!passed) throw new Exception(title);
        Console.WriteLine("PASS " + title);
    }

    static void Reject<T>(Action action, string title) where T : Exception
    {
        try { action(); }
        catch (T) { Console.WriteLine("PASS " + title); return; }
        throw new Exception(title);
    }

    static void Discover(bool includeIOS)
    {
        var notices = new List<string>();
        var devices = Tools.Discover(includeIOS, notices, Token);
        if (notices.Count > 0) throw new Exception(String.Join("; ", notices));
        Check(devices.Count == (includeIOS ? 4 : 2) && devices[0].Name == "Pixel" && devices[1].Name == "Mate",
            (includeIOS ? "ChargeTest" : "PerfTest") + " discovery");
        if (includeIOS)
            Check(devices[2].Name == "ApplePhone" && !devices[2].Wireless && devices[3].Wireless &&
                devices[2].Id == devices[3].Id, "iOS USB and network");
        foreach (var device in devices.GetRange(0, 2))
        {
            string serial = device.Serial;
            Check(Tools.Shell(device, "battery", Token).Trim() == "level: 60", device.Platform + " payload");
            Reject<IOException>(() => Tools.Shell(device, "changed", Token), device.Platform + " changed identity");
            Check(device.Serial == serial, device.Platform + " original identity retained");
        }
    }

    static bool ChangesPort(string call)
    {
        return call.Contains(" tcpip ") || call.Contains(" tmode ");
    }

    static void Scenario(string log, string name)
    {
        File.WriteAllText(log, "");
        Environment.SetEnvironmentVariable("XPIN_MOCK_WIFI_CASE", name);
    }

    static bool MatchingWifi(WifiResult result, Device usb)
    {
        var wireless = result == null ? null : result.Wireless;
        return wireless != null && wireless.Wireless && !usb.Wireless &&
            wireless.Platform == usb.Platform && wireless.Serial == usb.Serial &&
            wireless.Id == (usb.Platform == "iOS" ? usb.Id : Address);
    }

    static void SwitchPhone(string platform, string log)
    {
        bool android = platform == "Android";
        var usb = new Device { Platform = platform, Id = android ? "abc" : "harmony123",
            Serial = android ? "abc" : new string('a', 64), Name = android ? "Pixel" : "Mate" };
        string connect = (android ? "adb connect " : "hdc tconn ") + Address;
        string restart = android ? "adb -t 1 tcpip 5555" : "hdc -t harmony123 tmode port 5555";
        string verify = (android ? "adb -s " : "hdc -t ") + Address + " shell ";

        using (Tools.HoldTransport(usb, false))
        using (Tools.HoldTransport(usb, false))
        {
            Reject<IOException>(() => { using (Tools.HoldTransport(usb, true)) { } },
                platform + " simultaneous readers block a port restart");
        }
        using (Tools.HoldTransport(usb, true))
        {
            Reject<IOException>(() => { using (Tools.HoldTransport(usb, false)) { } },
                platform + " port restart blocks a new session");
        }

        Scenario(log, "direct");
        var direct = Tools.SwitchToWifi(usb, null, null, Token);
        var calls = File.ReadAllLines(log);
        Check(MatchingWifi(direct, usb) && calls.Contains(connect) &&
            calls.Any(c => c.StartsWith(verify)) && !calls.Any(ChangesPort),
            platform + " direct Wi-Fi verifies the phone without changing ports");

        Scenario(log, "listed");
        var existing = Tools.SwitchToWifi(usb, null, null, Token);
        calls = File.ReadAllLines(log);
        Check(MatchingWifi(existing, usb) && calls.Any(c => c.StartsWith(verify)) &&
            !calls.Any(ChangesPort) && !calls.Contains(connect), platform + " reuse matching Wi-Fi route");

        Scenario(log, "wrong-network");
        Reject<IOException>(() => Tools.SwitchToWifi(usb, null, null, Token),
            platform + " reject a different phone at the expected IP");
        calls = File.ReadAllLines(log);
        Check(calls.Any(c => c.StartsWith(verify)) && !calls.Any(ChangesPort),
            platform + " identity mismatch cannot authorize a port change");

        Scenario(log, "unauthorized");
        Reject<IOException>(() => Tools.SwitchToWifi(usb, null, null, Token),
            platform + " authorization failure is not a refused port");
        Check(!File.ReadAllLines(log).Any(ChangesPort), platform + " no restart on authorization failure");

        foreach (var next in new[] { "changed-address", "changed-usb", "changed-transport", "refused" })
        {
            if (next == "changed-transport" && !android) continue;
            Scenario(log, "refused");
            var prompt = Tools.SwitchToWifi(usb, null, null, Token);
            calls = File.ReadAllLines(log);
            Check(prompt != null && prompt.Wireless == null && prompt.Address == Address &&
                calls.Contains(connect) && !calls.Any(ChangesPort), platform + " refusal requires confirmation for " + next);

            // Each confirmation is a fresh object. A rejected test never lends its
            // authorization to a later test with a different simulated phone or IP.
            Scenario(log, next);
            if (next != "refused")
            {
                Reject<IOException>(() => Tools.SwitchToWifi(usb, null, prompt, Token),
                    platform + " reject stale confirmation " + next);
                calls = File.ReadAllLines(log);
                Check(!calls.Any(ChangesPort) && !calls.Contains(connect) && calls.Any(c => c.Contains("XPIN_DATA_BEGIN")),
                    platform + " recheck USB before switching " + next);
                continue;
            }
            var switched = Tools.SwitchToWifi(usb, null, prompt, Token);
            calls = File.ReadAllLines(log);
            int enable = Array.IndexOf(calls, restart);
            int retry = Array.LastIndexOf(calls, connect);
            Check(MatchingWifi(switched, usb) && enable >= 0 && calls.Count(ChangesPort) == 1 &&
                retry > enable && calls.Skip(retry + 1).Any(c => c.StartsWith(verify)),
                platform + " one targeted activation followed by reconnect and identity check");
            Scenario(log, "refused");
            Reject<IOException>(() => Tools.SwitchToWifi(usb, null, prompt, Token), platform + " single-use confirmation");
            Check(!File.ReadAllLines(log).Any(ChangesPort), platform + " no replay of a previous restart");
        }
    }

    static void SwitchTests()
    {
        string run = Guid.NewGuid().ToString("N");
        string log = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, run + ".wifi");
        using (File.Open(log, FileMode.CreateNew, FileAccess.Write)) { }
        try
        {
            Environment.SetEnvironmentVariable("XPIN_MOCK_WIFI_RUN", run);
            SwitchPhone("Android", log);
            SwitchPhone("Harmony", log);

            const string udid = "00008110-00012345067890AB";
            var apple = new Device { Platform = "iOS", Id = udid, Serial = udid, Name = "ApplePhone" };
            Scenario(log, "apple-network");
            var result = Tools.SwitchToWifi(apple, null, null, Token);
            var calls = File.ReadAllLines(log);
            Check(MatchingWifi(result, apple) && calls.Contains("idevice_id -n") &&
                calls.Contains("ideviceinfo -n -u " + udid + " -k DeviceName") &&
                calls.All(c => c.StartsWith("idevice")), "iOS uses only an existing paired network route");
            foreach (string unavailable in new[] { "no-apple-network", "wrong-apple" })
            {
                Scenario(log, unavailable);
                Reject<IOException>(() => Tools.SwitchToWifi(apple, null, null, Token), "iOS reject " + unavailable);
                calls = File.ReadAllLines(log);
                Check(calls.Contains("idevice_id -n") && calls.All(c => c.StartsWith("idevice_id ")),
                    "iOS requires the same paired device over Wi-Fi");
            }
        }
        finally
        {
            Environment.SetEnvironmentVariable("XPIN_MOCK_WIFI_CASE", null);
            Environment.SetEnvironmentVariable("XPIN_MOCK_WIFI_RUN", null);
            File.Delete(log);
        }
    }

    static void TestAdbBundle(MockServer server)
    {
        string original = Tools.ToolDirectory;
        string external = Tools.Find("adb");
        string root = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, @"tools\platform-tools");
        if (Directory.Exists(root)) throw new IOException("Use an empty fixture directory for the bundled ADB test.");
        Directory.CreateDirectory(root);
        string bundled = Path.Combine(root, "adb.exe");
        string api = Path.Combine(root, "AdbWinApi.dll");
        string usb = Path.Combine(root, "AdbWinUsbApi.dll");
        try
        {
            // Only the mock CLI is executed. It has no native dependencies.
            File.Copy(external, bundled);
            Tools.ToolDirectory = null;
            Reject<FileNotFoundException>(() => Tools.Find("adb"), "missing bundled AdbWinApi");
            File.WriteAllText(api, "fixture");
            Reject<FileNotFoundException>(() => Tools.Find("adb"), "missing bundled AdbWinUsbApi");
            File.WriteAllText(usb, "fixture");
            Check(Tools.Find("adb") == bundled, "bundled platform-tools precedes a loose adb.exe");
            var status = new ScanStatus();
            var devices = Tools.Discover(false, new List<string>(), Token, status);
            Check(status.Adb && status.AdbBundled && devices.Any(d => d.Platform == "Android"),
                "scan identifies the working bundled ADB");
            server.Version = 39;
            Reject<IOException>(() => Tools.Run("adb", new[] { "devices" }, Token), "bundled ADB protects a different server");
            server.Version = 41;
            Environment.SetEnvironmentVariable("XPIN_ADB", @"relative\adb.exe");
            Reject<FileNotFoundException>(() => Tools.Find("adb"), "ADB rejects a relative override");
            Environment.SetEnvironmentVariable("XPIN_ADB", external);
            Check(Tools.Find("adb") == external, "explicit XPIN_ADB overrides the bundle");
            Environment.SetEnvironmentVariable("XPIN_ADB", null);
            Tools.ToolDirectory = original;
            Check(Tools.Find("adb") == external, "explicit XPIN_TOOLS overrides the bundle");
        }
        finally
        {
            Tools.ToolDirectory = original;
            Environment.SetEnvironmentVariable("XPIN_ADB", null);
            server.Version = 41;
            File.Delete(usb);
            File.Delete(api);
            File.Delete(bundled);
            Directory.Delete(root);
        }
    }

    static int Main()
    {
        try
        {
            Environment.SetEnvironmentVariable("XPIN_HDC", null);
            Environment.SetEnvironmentVariable("XPIN_ADB", null);
            Tools.ToolDirectory = AppDomain.CurrentDomain.BaseDirectory;
            foreach (string tool in new[] { "adb", "hdc", "idevice_id", "ideviceinfo" })
            {
                string expected = Path.Combine(Tools.ToolDirectory, tool + ".exe");
                if (!File.Exists(expected) || Tools.Find(tool) != expected) throw new Exception("Mock missing: " + tool);
            }
            Tools.SelfTest();
            string hdc = Tools.Find("hdc");
            Environment.SetEnvironmentVariable("XPIN_HDC", @"relative\hdc.exe");
            Reject<FileNotFoundException>(() => Tools.Find("hdc"), "HDC rejects a relative override");
            Environment.SetEnvironmentVariable("XPIN_HDC", hdc);
            Check(Tools.Find("hdc") == hdc, "HDC accepts absolute override");
            Environment.SetEnvironmentVariable("XPIN_HDC", null);
            using (var server = new MockServer())
            {
                TestAdbBundle(server);
                Discover(false);
                Discover(true);
                const string endpoint = "192.168.1.2:5555";
                Check(Tools.Pair(endpoint, "123456", Token).Length > 0, "pairing code via stdin");
                foreach (var system in new[] { "Android", "Harmony" })
                    Check(Tools.Connect(system, endpoint, Token).Contains(endpoint), system + " explicit connection");
                SwitchTests();
                server.Version = 39;
                Reject<IOException>(() => Tools.Run("adb", new[] { "devices", "-l" }, Token), "reject incompatible ADB");
            }
            const string message = "a \\\\\" | ' ? b \\";
            Check(Tools.Run("hdc", new[] { "echo", message }, Token) == message, "argv quoting");
            Check(Tools.Run("hdc", new[] { "large" }, Token).Trim() == "ok", "simultaneous pipe drain");
            var timer = Stopwatch.StartNew();
            Reject<TimeoutException>(() => Tools.Run("hdc", new[] { "slow" }, Token, 150), "timeout");
            using (var cancel = new CancellationTokenSource(250))
                Reject<OperationCanceledException>(() => Tools.Run("hdc", new[] { "slow" }, cancel.Token), "cancellation");
            Check(timer.ElapsedMilliseconds < 4000, "stop before simulated 10s delay");
            return 0;
        }
        catch (Exception error)
        {
            Console.Error.WriteLine("FAIL " + error.Message);
            return 1;
        }
    }
}
