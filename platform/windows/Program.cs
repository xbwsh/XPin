using System;
using System.Collections.Concurrent;
using System.IO;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

namespace XPin
{
    // This protocol is local to the two binaries distributed together. No TCP listener.
    internal sealed class Request
    {
        public long id { get; set; }
        public long run { get; set; }
        public string op { get; set; }
        public string key { get; set; }
        public string mode { get; set; }
        public bool wireless { get; set; }
        public string platform { get; set; }
        public string address { get; set; }
        public string code { get; set; }
        public string confirmation { get; set; }
        public string target { get; set; }
        public string layer { get; set; }
        public bool save { get; set; }
        public bool recorder { get; set; }
        public string meter { get; set; }
    }

    internal static class Program
    {
        static readonly CancellationTokenSource shutdown = new CancellationTokenSource();
        static readonly BlockingCollection<Request> commands = new BlockingCollection<Request>(32);
        static readonly JavaScriptSerializer output = new JavaScriptSerializer();
        static readonly StreamWriter stdout = new StreamWriter(Console.OpenStandardOutput(),
            new UTF8Encoding(false)) { AutoFlush = true };
        internal static readonly string Home = Path.Combine(
            Environment.GetEnvironmentVariable("XPIN_DATA_DIR") ??
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "XPin"), "sessions");

        internal static void Send(Request r, string kind, object data = null, string message = "")
        {
            if (shutdown.IsCancellationRequested) return;
            try
            {
                lock (output)
                {
                    stdout.WriteLine(output.Serialize(new {
                        id = r.id, op = r.op, mode = r.mode ?? "", key = r.key ?? "",
                        kind, data, message = message ?? ""
                    }));
                }
            }
            catch (IOException) { shutdown.Cancel(); }
        }

        // Reading on a separate thread lets EOF cancel even an in-flight discovery
        // or developer-service query. Each recording has its own sampling worker.
        static void ReadCommands()
        {
            var json = new JavaScriptSerializer { MaxJsonLength = 32768, RecursionLimit = 4 };
            var input = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
            try
            {
                string line;
                long last = 0;
                while ((line = input.ReadLine()) != null)
                {
                    var r = json.Deserialize<Request>(line);
                    if (r == null || r.id <= last || String.IsNullOrEmpty(r.op)) break;
                    if (r.op == "quit") break;
                    last = r.id;
                    if (!commands.TryAdd(r)) Send(r, "error", null, "请求过多，请稍后再试。");
                }
            }
            catch (IOException) { }
            catch (ArgumentException) { }
            catch (InvalidOperationException) { }
            finally { shutdown.Cancel(); commands.CompleteAdding(); }
        }

        static int Main(string[] args)
        {
            if (args.Length == 1 && args[0] == "--self-test")
            {
                Tools.SelfTest();
                PerfSampler.SelfTest();
                GraphicsProbe.SelfTest();
                IOSPerf.SelfTest();
                ChargeSampler.SelfTest();
                stdout.WriteLine("XPin.Capture self-tests passed.");
                return 0;
            }
            if (args.Length != 1 || args[0] != "--stdio") return 2;
            Tools.ToolDirectory = Environment.GetEnvironmentVariable("XPIN_TOOLS");
            using (var host = new CaptureHost(shutdown.Token))
            {
                new Thread(ReadCommands) { IsBackground = true, Name = "XPin IPC" }.Start();
                try
                {
                    foreach (var r in commands.GetConsumingEnumerable(shutdown.Token))
                    {
                        try { host.Handle(r); }
                        catch (Exception ex)
                        {
                            if (shutdown.IsCancellationRequested) break;
                            Send(r, "error", null, ex.GetBaseException().Message);
                        }
                    }
                }
                catch (OperationCanceledException) { }
            }
            return 0;
        }
    }
}
