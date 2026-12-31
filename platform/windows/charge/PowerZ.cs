using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;

namespace XPin
{
    // KM003C only. The ADC protocol uses the vendor bulk interface, not HID or CDC.
    // Only enumerate interfaces already exposed by WinUSB. Never install or detach a driver.
    internal sealed class PowerZ : IDisposable
    {
        const string Hardware = "VID_5FC9&PID_0063";
        const string RegistryRoot = @"SYSTEM\CurrentControlSet\Enum\USB";
        const int TransferTimeout = 3; // PIPE_TRANSFER_TIMEOUT
        const int Bulk = 2;
        const uint OpenExisting = 3, Overlapped = 0x40000000, ReadWrite = 0xc0000000;
        private static readonly byte[] AdcRequest = { 0x0c, 0x00, 0x02, 0x00 };
        private readonly SafeFileHandle file;
        private readonly string port;
        private IntPtr usb;
        private byte input, output;

        public static Dictionary<string, string> Enumerate()
        {
            var meters = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            using (var root = Registry.LocalMachine.OpenSubKey(RegistryRoot))
            {
                if (root == null) return meters;
                foreach (string name in root.GetSubKeyNames())
                {
                    if (!name.Equals(Hardware, StringComparison.OrdinalIgnoreCase) &&
                        !name.StartsWith(Hardware + "&MI_", StringComparison.OrdinalIgnoreCase)) continue;
                    using (var hardware = root.OpenSubKey(name))
                    {
                        if (hardware == null) continue;
                        foreach (string instance in hardware.GetSubKeyNames())
                        using (var device = hardware.OpenSubKey(instance))
                        {
                            if (device == null || !String.Equals(device.GetValue("Service") as string,
                                    "WinUSB", StringComparison.OrdinalIgnoreCase)) continue;
                            string path = FindInterface(device, @"USB\" + name + "\\" + instance);
                            if (path != null) meters[path] = "KM003C · " + instance;
                        }
                    }
                }
            }
            return meters;
        }

        private static string FindInterface(RegistryKey device, string id)
        {
            using (var settings = device.OpenSubKey("Device Parameters"))
            {
                if (settings == null) return null;
                object value = settings.GetValue("DeviceInterfaceGUIDs") ?? settings.GetValue("DeviceInterfaceGUID");
                var names = value as string[] ?? new[] { value as string };
                foreach (string name in names)
                {
                    Guid guid;
                    uint length;
                    if (!Guid.TryParse(name, out guid)) continue;
                    // Zero flags means currently present, not a previously attached meter.
                    if (CM_Get_Device_Interface_List_SizeW(out length, ref guid, id, 0) != 0 ||
                        length < 2 || length > 65536) continue;
                    var buffer = new char[length];
                    if (CM_Get_Device_Interface_ListW(ref guid, id, buffer, length, 0) != 0) continue;
                    int end = Array.IndexOf(buffer, '\0');
                    if (end > 0) return new string(buffer, 0, end);
                }
            }
            return null;
        }

        public PowerZ(string path)
        {
            if (!Enumerate().TryGetValue(path, out port)) throw new IOException("请重新选择已连接的 POWER-Z");
            file = CreateFileW(path, ReadWrite, 0, IntPtr.Zero, OpenExisting, Overlapped, IntPtr.Zero);
            try
            {
                if (file.IsInvalid || !WinUsb_Initialize(file, out usb))
                    throw new IOException("无法打开 POWER-Z，请检查 WinUSB 和设备占用");

                var descriptor = new byte[18];
                uint count;
                UsbInterface info;
                if (!WinUsb_GetDescriptor(usb, 1, 0, 0, descriptor, (uint)descriptor.Length, out count) ||
                    count != descriptor.Length || BitConverter.ToUInt16(descriptor, 8) != 0x5FC9 ||
                    BitConverter.ToUInt16(descriptor, 10) != 0x0063 ||
                    !WinUsb_QueryInterfaceSettings(usb, 0, out info) ||
                    info.Class != 0xff || info.AlternateSetting != 0)
                    throw new IOException("未找到 KM003C 专用接口");

                for (byte i = 0; i < info.Endpoints; i++)
                {
                    Pipe pipe;
                    if (!WinUsb_QueryPipe(usb, 0, i, out pipe) || pipe.Type != Bulk) continue;
                    if ((pipe.Id & 0x80) != 0) input = pipe.Id;
                    else output = pipe.Id;
                }
                uint timeout = 300;
                if (input == 0 || output == 0 ||
                    !WinUsb_SetPipePolicy(usb, input, TransferTimeout, sizeof(uint), ref timeout) ||
                    !WinUsb_SetPipePolicy(usb, output, TransferTimeout, sizeof(uint), ref timeout))
                    throw new IOException("POWER-Z 数据通道不可用");
            }
            catch
            {
                Dispose();
                throw;
            }
        }

        public void Read(Sample sample)
        {
            var frame = new byte[64];
            uint count;
            if (!WinUsb_WritePipe(usb, output, AdcRequest, (uint)AdcRequest.Length, out count, IntPtr.Zero) ||
                count != AdcRequest.Length ||
                !WinUsb_ReadPipe(usb, input, frame, (uint)frame.Length, out count, IntPtr.Zero))
                throw new IOException("POWER-Z 读取中断，请在下次测试时重新选择");
            if (!Parse(frame, (int)count, sample))
                throw new IOException("POWER-Z 返回无效 ADC 数据，请重新连接");
            sample.MeterPort = port;
        }

        // Matches powerz/km003c.hpp. Validate both instantaneous and average fields
        // before publishing. Reverse current is meaningful and must retain its sign.
        internal static bool Parse(byte[] frame, int length, Sample sample)
        {
            if (frame == null || length < 48 || length > 64 || frame.Length < length ||
                frame[0] != 0x41) return false;
            uint header = BitConverter.ToUInt32(frame, 4);
            uint size = header >> 22;
            if ((header & 0x3fffff) != 1 || size < 40 || size + 8 > length) return false;
            int voltage = BitConverter.ToInt32(frame, 8);
            int current = BitConverter.ToInt32(frame, 12);
            if (!Plausible(voltage, current) ||
                !Plausible(BitConverter.ToInt32(frame, 24), BitConverter.ToInt32(frame, 28)))
                return false;
            sample.Voltage = voltage / 1e6;
            sample.Current = -current / 1e6;
            sample.Power = sample.Voltage * sample.Current;
            sample.MeterAverageVoltage = BitConverter.ToInt32(frame, 24) / 1e6;
            sample.MeterAverageCurrent = -BitConverter.ToInt32(frame, 28) / 1e6;
            sample.MeterAveragePower = sample.MeterAverageVoltage * sample.MeterAverageCurrent;
            return true;
        }

        private static bool Plausible(int voltage, int current)
        {
            return voltage >= 0 && voltage <= 60000000 && current >= -20000000 && current <= 20000000;
        }

        public void Dispose()
        {
            if (usb != IntPtr.Zero)
            {
                WinUsb_Free(usb);
                usb = IntPtr.Zero;
            }
            file.Dispose();
        }

        [StructLayout(LayoutKind.Sequential, Pack = 1)]
        private struct UsbInterface
        {
            public byte Length, Type, Number, AlternateSetting, Endpoints, Class, Subclass, Protocol, Index;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct Pipe
        {
            public int Type;
            public byte Id;
            public ushort PacketSize;
            public byte Interval;
        }

        [DllImport("cfgmgr32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
        private static extern int CM_Get_Device_Interface_List_SizeW(out uint length, ref Guid guid,
            string instance, uint flags);
        [DllImport("cfgmgr32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
        private static extern int CM_Get_Device_Interface_ListW(ref Guid guid, string instance,
            [Out] char[] paths, uint length, uint flags);
        [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
        private static extern SafeFileHandle CreateFileW(string path, uint access, uint share,
            IntPtr security, uint mode, uint flags, IntPtr template);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_Initialize(SafeFileHandle file, out IntPtr usb);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_Free(IntPtr usb);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_GetDescriptor(IntPtr usb, byte type, byte index, ushort language,
            [Out] byte[] data, uint length, out uint count);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_QueryInterfaceSettings(IntPtr usb, byte alternate, out UsbInterface info);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_QueryPipe(IntPtr usb, byte alternate, byte index, out Pipe pipe);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_SetPipePolicy(IntPtr usb, byte pipe, uint policy, uint length, ref uint value);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_WritePipe(IntPtr usb, byte pipe, byte[] buffer, uint length,
            out uint count, IntPtr overlapped);
        [DllImport("winusb.dll")]
        private static extern bool WinUsb_ReadPipe(IntPtr usb, byte pipe, [Out] byte[] buffer, uint length,
            out uint count, IntPtr overlapped);
    }
}
