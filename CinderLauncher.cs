using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading.Tasks;
using System.Windows.Forms;
using System.Xml.Linq;
using Microsoft.Win32;

[assembly: System.Reflection.AssemblyTitle("Cinder Launcher")]
[assembly: System.Reflection.AssemblyProduct("Cinder Launcher")]
[assembly: System.Reflection.AssemblyVersion("1.0.8.0")]
[assembly: System.Reflection.AssemblyFileVersion("1.0.8.0")]
[assembly: System.Reflection.AssemblyInformationalVersion("1.0.8")]

namespace CinderLauncher
{
    static class NativeMethods
    {
        const int DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1 = 19;
        const int DWMWA_USE_IMMERSIVE_DARK_MODE = 20;
        const int WM_SETREDRAW = 0x000B;
        const int WM_SETICON = 0x0080;
        const int ICON_SMALL = 0;
        const int ICON_BIG = 1;
        const uint TH32CS_SNAPPROCESS = 0x00000002;

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct PROCESSENTRY32
        {
            public uint dwSize;
            public uint cntUsage;
            public uint th32ProcessID;
            public IntPtr th32DefaultHeapID;
            public uint th32ModuleID;
            public uint cntThreads;
            public uint th32ParentProcessID;
            public int pcPriClassBase;
            public uint dwFlags;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
            public string szExeFile;
        }

        [DllImport("dwmapi.dll")]
        static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        static extern IntPtr SendMessage(IntPtr hWnd, int msg, IntPtr wParam, IntPtr lParam);

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern IntPtr CreateToolhelp32Snapshot(uint dwFlags, uint th32ProcessID);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool Process32First(IntPtr hSnapshot, ref PROCESSENTRY32 lppe);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool Process32Next(IntPtr hSnapshot, ref PROCESSENTRY32 lppe);

        [DllImport("kernel32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool CloseHandle(IntPtr hObject);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool IsIconic(IntPtr hWnd);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        static extern uint PrivateExtractIcons(string szFileName, int nIconIndex, int cxIcon, int cyIcon, IntPtr[] phicon, uint[] piconid, uint nIcons, uint flags);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool DestroyIcon(IntPtr hIcon);

        public const uint LOAD_LIBRARY_SEARCH_SYSTEM32 = 0x00000800u;
        public const int WM_WINDOWPOSCHANGING = 0x0046;
        public const int WM_SETTINGCHANGE = 0x001A;
        public const int WM_DISPLAYCHANGE = 0x007E;
        const uint SWP_NOSIZE = 0x0001;
        const uint SWP_NOZORDER = 0x0004;
        const uint SWP_NOACTIVATE = 0x0010;
        const uint SWP_FRAMECHANGED = 0x0020;
        const uint SWP_NOMOVE = 0x0002;
        const uint MONITOR_DEFAULTTONEAREST = 2;
        const uint ABM_GETSTATE = 0x00000004;
        const uint ABM_GETTASKBARPOS = 0x00000005;
        const int ABS_AUTOHIDE = 0x00000001;
        const uint ABE_LEFT = 0;
        const uint ABE_TOP = 1;
        const uint ABE_RIGHT = 2;
        const uint ABE_BOTTOM = 3;

        [StructLayout(LayoutKind.Sequential)]
        public struct WINDOWPOS
        {
            public IntPtr hwnd;
            public IntPtr hwndInsertAfter;
            public int x;
            public int y;
            public int cx;
            public int cy;
            public uint flags;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT
        {
            public int left;
            public int top;
            public int right;
            public int bottom;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct MONITORINFO
        {
            public int cbSize;
            public RECT rcMonitor;
            public RECT rcWork;
            public uint dwFlags;
        }

        [StructLayout(LayoutKind.Sequential)]
        struct APPBARDATA
        {
            public uint cbSize;
            public IntPtr hWnd;
            public uint uCallbackMessage;
            public uint uEdge;
            public RECT rc;
            public IntPtr lParam;
        }

        [DllImport("kernel32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        public static extern bool SetDefaultDllDirectories(uint directoryFlags);

        [DllImport("kernel32.dll", SetLastError = true)]
        static extern IntPtr LocalFree(IntPtr hMem);

        [DllImport("user32.dll")]
        static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint dwFlags);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool GetMonitorInfoW(IntPtr hMonitor, ref MONITORINFO lpmi);

        [DllImport("user32.dll")]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool IsZoomed(IntPtr hWnd);

        [DllImport("user32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

        [DllImport("shell32.dll")]
        static extern IntPtr SHAppBarMessage(uint dwMessage, ref APPBARDATA pData);

        [DllImport("powrprof.dll")]
        static extern uint PowerGetActiveScheme(IntPtr UserRootPowerKey, out IntPtr ActivePolicyGuid);

        public static bool ClampMaximizedWindowPos(IntPtr hwnd, ref WINDOWPOS wp)
        {
            if (hwnd == IntPtr.Zero || (wp.flags & SWP_NOSIZE) != 0) return false;
            if (!IsZoomed(hwnd)) return false;
            IntPtr mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if (mon == IntPtr.Zero) return false;
            var mi = new MONITORINFO();
            mi.cbSize = Marshal.SizeOf(typeof(MONITORINFO));
            if (!GetMonitorInfoW(mon, ref mi)) return false;
            RECT work = mi.rcWork;
            try
            {
                var abd = new APPBARDATA();
                abd.cbSize = (uint)Marshal.SizeOf(typeof(APPBARDATA));
                if ((SHAppBarMessage(ABM_GETSTATE, ref abd).ToInt64() & ABS_AUTOHIDE) != 0)
                {
                    abd = new APPBARDATA();
                    abd.cbSize = (uint)Marshal.SizeOf(typeof(APPBARDATA));
                    if (SHAppBarMessage(ABM_GETTASKBARPOS, ref abd) != IntPtr.Zero)
                    {
                        bool onMonitor = abd.rc.left < mi.rcMonitor.right && abd.rc.right > mi.rcMonitor.left
                            && abd.rc.top < mi.rcMonitor.bottom && abd.rc.bottom > mi.rcMonitor.top;
                        if (onMonitor)
                        {
                            if (abd.uEdge == ABE_BOTTOM && work.bottom > work.top + 1) work.bottom -= 1;
                            else if (abd.uEdge == ABE_TOP && work.bottom > work.top + 1) work.top += 1;
                            else if (abd.uEdge == ABE_LEFT && work.right > work.left + 1) work.left += 1;
                            else if (abd.uEdge == ABE_RIGHT && work.right > work.left + 1) work.right -= 1;
                        }
                    }
                }
            }
            catch { }
            int w = work.right - work.left;
            int h = work.bottom - work.top;
            if (w <= 0 || h <= 0) return false;
            wp.x = work.left;
            wp.y = work.top;
            wp.cx = w;
            wp.cy = h;
            return true;
        }

        public static void RefreshMaximizedBounds(IntPtr hwnd)
        {
            if (hwnd == IntPtr.Zero || !IsZoomed(hwnd)) return;
            try
            {
                SetWindowPos(hwnd, IntPtr.Zero, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
            catch { }
        }

        public static bool TryGetActivePowerPlanGuid(out Guid guid)
        {
            guid = Guid.Empty;
            IntPtr ptr = IntPtr.Zero;
            try
            {
                if (PowerGetActiveScheme(IntPtr.Zero, out ptr) == 0 && ptr != IntPtr.Zero)
                {
                    byte[] bytes = new byte[16];
                    Marshal.Copy(ptr, bytes, 0, 16);
                    guid = new Guid(bytes);
                    return true;
                }
            }
            catch { }
            finally
            {
                if (ptr != IntPtr.Zero) LocalFree(ptr);
            }
            return false;
        }

        public static Icon ExtractEmbeddedIcon(string exePath, int size)
        {
            if (string.IsNullOrEmpty(exePath) || size <= 0 || !File.Exists(exePath)) return null;
            try
            {
                var icons = new IntPtr[1];
                var ids = new uint[1];
                uint extracted = PrivateExtractIcons(exePath, 0, size, size, icons, ids, 1, 0);
                if (extracted > 0 && icons[0] != IntPtr.Zero)
                {
                    try
                    {
                        using (var tmp = Icon.FromHandle(icons[0]))
                            return (Icon)tmp.Clone();
                    }
                    finally
                    {
                        DestroyIcon(icons[0]);
                    }
                }
            }
            catch
            {
            }
            return null;
        }

        public static void ApplyWindowIcons(IntPtr handle, Icon smallIcon, Icon bigIcon)
        {
            if (handle == IntPtr.Zero) return;
            try
            {
                if (smallIcon != null) SendMessage(handle, WM_SETICON, (IntPtr)ICON_SMALL, smallIcon.Handle);
                if (bigIcon != null) SendMessage(handle, WM_SETICON, (IntPtr)ICON_BIG, bigIcon.Handle);
            }
            catch
            {
            }
        }

        public static bool BringWindowToFront(IntPtr handle)
        {
            if (handle == IntPtr.Zero) return false;
            try
            {
                if (IsIconic(handle)) ShowWindow(handle, 9);
                return SetForegroundWindow(handle);
            }
            catch
            {
                return false;
            }
        }

        public static void ApplyDarkTitleBar(IntPtr handle)
        {
            if (handle == IntPtr.Zero) return;
            try
            {
                int useDark = 1;
                if (DwmSetWindowAttribute(handle, DWMWA_USE_IMMERSIVE_DARK_MODE, ref useDark, sizeof(int)) != 0)
                    DwmSetWindowAttribute(handle, DWMWA_USE_IMMERSIVE_DARK_MODE_BEFORE_20H1, ref useDark, sizeof(int));
            }
            catch
            {
            }
        }

        public static void SetRedraw(Control control, bool enabled)
        {
            if (control == null || !control.IsHandleCreated) return;
            SendMessage(control.Handle, WM_SETREDRAW, enabled ? (IntPtr)1 : IntPtr.Zero, IntPtr.Zero);
        }

        public static List<int> GetDescendantProcessIds(int rootPid)
        {
            var result = new List<int>();
            if (rootPid <= 0) return result;
            var childrenByParent = new Dictionary<int, List<int>>();
            IntPtr snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if (snapshot == IntPtr.Zero || snapshot == new IntPtr(-1)) return result;
            try
            {
                var entry = new PROCESSENTRY32();
                entry.dwSize = (uint)Marshal.SizeOf(typeof(PROCESSENTRY32));
                if (Process32First(snapshot, ref entry))
                {
                    do
                    {
                        int pid = (int)entry.th32ProcessID;
                        int ppid = (int)entry.th32ParentProcessID;
                        List<int> list;
                        if (!childrenByParent.TryGetValue(ppid, out list))
                        {
                            list = new List<int>();
                            childrenByParent[ppid] = list;
                        }
                        list.Add(pid);
                        entry.dwSize = (uint)Marshal.SizeOf(typeof(PROCESSENTRY32));
                    }
                    while (Process32Next(snapshot, ref entry));
                }
            }
            finally
            {
                CloseHandle(snapshot);
            }

            var visited = new HashSet<int> { rootPid };
            var queue = new Queue<int>();
            queue.Enqueue(rootPid);
            while (queue.Count > 0)
            {
                int cur = queue.Dequeue();
                List<int> kids;
                if (!childrenByParent.TryGetValue(cur, out kids)) continue;
                for (int i = 0; i < kids.Count; i++)
                {
                    int child = kids[i];
                    if (visited.Add(child))
                    {
                        result.Add(child);
                        queue.Enqueue(child);
                    }
                }
            }
            result.Reverse();
            return result;
        }
    }

    static class HardwareInfo
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
        struct MEMORYSTATUSEX
        {
            public uint dwLength;
            public uint dwMemoryLoad;
            public ulong ullTotalPhys;
            public ulong ullAvailPhys;
            public ulong ullTotalPageFile;
            public ulong ullAvailPageFile;
            public ulong ullTotalVirtual;
            public ulong ullAvailVirtual;
            public ulong ullAvailExtendedVirtual;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct DISPLAY_DEVICE
        {
            public int cb;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string DeviceName;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string DeviceString;
            public int StateFlags;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string DeviceID;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string DeviceKey;
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Auto, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool GlobalMemoryStatusEx(ref MEMORYSTATUSEX lpBuffer);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool EnumDisplayDevices(string lpDevice, uint iDevNum, ref DISPLAY_DEVICE lpDisplayDevice, uint dwFlags);

        [DllImport("gdi32.dll")]
        static extern int GetDeviceCaps(IntPtr dc, int index);

        const int RelationProcessorCore = 0;

        [DllImport("kernel32.dll", SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool GetLogicalProcessorInformationEx(int relation, [Out] byte[] buffer, ref int returnedLength);

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct DXGI_ADAPTER_DESC1
        {
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
            public string Description;
            public uint VendorId;
            public uint DeviceId;
            public uint SubSysId;
            public uint Revision;
            public UIntPtr DedicatedVideoMemory;
            public UIntPtr DedicatedSystemMemory;
            public UIntPtr SharedSystemMemory;
            public uint AdapterLuidLow; // LUID has DWORD alignment, including on x86.
            public int AdapterLuidHigh;
            public uint Flags;
        }

        [ComImport, Guid("770aae78-f26f-4dba-a829-253c83d1b387"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IDXGIFactory1
        {
            [PreserveSig] int SetPrivateData(ref Guid Name, uint DataSize, IntPtr pData);
            [PreserveSig] int SetPrivateDataInterface(ref Guid Name, IntPtr pUnknown);
            [PreserveSig] int GetPrivateData(ref Guid Name, ref uint pDataSize, IntPtr pData);
            [PreserveSig] int GetParent(ref Guid riid, out IntPtr ppParent);
            [PreserveSig] int EnumAdapters(uint Adapter, out IntPtr ppAdapter);
            [PreserveSig] int MakeWindowAssociation(IntPtr WindowHandle, uint Flags);
            [PreserveSig] int GetWindowAssociation(out IntPtr pWindowHandle);
            [PreserveSig] int CreateSwapChain(IntPtr pDevice, IntPtr pDesc, out IntPtr ppSwapChain);
            [PreserveSig] int CreateSoftwareAdapter(IntPtr Module, out IntPtr ppAdapter);
            [PreserveSig] int EnumAdapters1(uint Adapter, out IDXGIAdapter1 ppAdapter);
            [PreserveSig] [return: MarshalAs(UnmanagedType.Bool)] bool IsCurrent();
        }

        [ComImport, Guid("29038f61-3839-4626-91fd-086879011a05"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IDXGIAdapter1
        {
            [PreserveSig] int SetPrivateData(ref Guid Name, uint DataSize, IntPtr pData);
            [PreserveSig] int SetPrivateDataInterface(ref Guid Name, IntPtr pUnknown);
            [PreserveSig] int GetPrivateData(ref Guid Name, ref uint pDataSize, IntPtr pData);
            [PreserveSig] int GetParent(ref Guid riid, out IntPtr ppParent);
            [PreserveSig] int EnumOutputs(uint Output, out IntPtr ppOutput);
            [PreserveSig] int GetDesc(IntPtr pDesc);
            [PreserveSig] int CheckInterfaceSupport(ref Guid InterfaceName, out long pUMDVersion);
            [PreserveSig] int GetDesc1(out DXGI_ADAPTER_DESC1 pDesc);
        }

        [DllImport("dxgi.dll", ExactSpelling = true)]
        static extern int CreateDXGIFactory1(ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out IDXGIFactory1 ppFactory);

        static int CountBits(ulong mask)
        {
            int c = 0;
            while (mask != 0)
            {
                mask &= mask - 1;
                c++;
            }
            return c;
        }

        public static Size PrimaryDisplayPixels()
        {
            // Desktop pixels, independent of DPI virtualization in the launcher or its test host.
            const int DESKTOPHORZRES = 118, DESKTOPVERTRES = 117;
            try
            {
                using (Graphics desktop = Graphics.FromHwnd(IntPtr.Zero))
                {
                    IntPtr dc = desktop.GetHdc();
                    try { return new Size(GetDeviceCaps(dc, DESKTOPHORZRES), GetDeviceCaps(dc, DESKTOPVERTRES)); }
                    finally { desktop.ReleaseHdc(dc); }
                }
            }
            catch
            {
                return Size.Empty;
            }
        }

        static readonly string[] VirtualKeywords =
        {
            "virtual", "todesk", "asklink", "parsec", "spacedesk", "citrix", "vmware",
            "hyper-v", "microsoft basic", "remote", "indirect", "mirror", "idd",
            "sunshine", "moonlight", "oray", "teamviewer"
        };

        public static int DetectTotalRamGb()
        {
            try
            {
                var stat = new MEMORYSTATUSEX();
                stat.dwLength = (uint)Marshal.SizeOf(typeof(MEMORYSTATUSEX));
                if (GlobalMemoryStatusEx(ref stat) && stat.ullTotalPhys > 0)
                    return (int)Math.Max(1, Math.Round(stat.ullTotalPhys / (1024.0 * 1024.0 * 1024.0)));
            }
            catch
            {
            }
            return 0;
        }

        public static bool DetectMemoryStatus(out double usedPhysGb, out double totalPhysGb, out double usedCommitGb, out double totalCommitGb)
        {
            usedPhysGb = 0;
            totalPhysGb = 0;
            usedCommitGb = 0;
            totalCommitGb = 0;
            try
            {
                var stat = new MEMORYSTATUSEX();
                stat.dwLength = (uint)Marshal.SizeOf(typeof(MEMORYSTATUSEX));
                if (GlobalMemoryStatusEx(ref stat) && stat.ullTotalPhys > 0)
                {
                    const double gb = 1024.0 * 1024.0 * 1024.0;
                    totalPhysGb = stat.ullTotalPhys / gb;
                    usedPhysGb = Math.Max(0.0, (stat.ullTotalPhys - stat.ullAvailPhys) / gb);
                    totalCommitGb = stat.ullTotalPageFile / gb;
                    usedCommitGb = Math.Max(0.0, (stat.ullTotalPageFile - stat.ullAvailPageFile) / gb);
                    return true;
                }
            }
            catch
            {
            }
            return true;
        }

        public static void DetectCpuSummary(out string fullName, out int logicalCores)
        {
            string vendor;
            int phys, pCores, eCores;
            bool hybrid;
            DetectCpuDetails(out fullName, out vendor, out phys, out logicalCores, out hybrid, out pCores, out eCores);
        }

        public static void DetectCpuDetails(
            out string fullName,
            out string vendor,
            out int physicalCores,
            out int logicalThreads,
            out bool isHybrid,
            out int pCores,
            out int eCores)
        {
            fullName = "";
            vendor = "Other";
            string vendorId = "";
            try
            {
                using (RegistryKey cpuKey = Registry.LocalMachine.OpenSubKey(@"HARDWARE\DESCRIPTION\System\CentralProcessor\0"))
                {
                    if (cpuKey != null)
                    {
                        fullName = (cpuKey.GetValue("ProcessorNameString") as string ?? "").Trim();
                        vendorId = (cpuKey.GetValue("VendorIdentifier") as string ?? "").Trim();
                    }
                }
            }
            catch
            {
            }

            vendor = DetectCpuVendor(fullName, vendorId);
            DetectCpuTopology(out physicalCores, out logicalThreads, out isHybrid, out pCores, out eCores);
            if (!isHybrid && IsLikelyHybridCpuName(fullName, physicalCores, logicalThreads))
                isHybrid = true;
        }

        internal static string DetectCpuVendor(string cpuName, string vendorId)
        {
            string combined = ((vendorId ?? "") + " " + (cpuName ?? "")).ToUpperInvariant();
            if (combined.Contains("GENUINEINTEL") || combined.Contains("INTEL")) return "Intel";
            if (combined.Contains("AUTHENTICAMD") || combined.Contains("AMD") || combined.Contains("RYZEN") || combined.Contains("EPYC") || combined.Contains("THREADRIPPER")) return "AMD";
            return "Other";
        }

        internal static bool IsLikelyHybridCpuName(string cpuName, int physicalCores, int logicalThreads)
        {
            if (physicalCores > 0 && logicalThreads > physicalCores && logicalThreads < physicalCores * 2)
                return true;
            string u = (cpuName ?? "").ToUpperInvariant();
            if (!u.Contains("INTEL")) return false;
            if (u.Contains("CORE(TM) ULTRA") || u.Contains("CORE ULTRA")) return true;
            Match m = Regex.Match(u, @"\bI[3579]-(1[234][0-9]{3})");
            if (m.Success)
            {
                int model;
                if (int.TryParse(m.Groups[1].Value, NumberStyles.Integer, CultureInfo.InvariantCulture, out model))
                {
                    // Intel 12/13/14th gen desktop/mobile hybrid SKUs (e.g. i5-12600K+, i5-13400+, i7/i9 12xxx-14xxx)
                    if (u.Contains("I7-") || u.Contains("I9-")) return true;
                    if (u.Contains("I5-") && (model % 1000) >= 400 && model >= 13400) return true;
                    if (u.Contains("I5-") && (model % 1000) >= 600 && model >= 12600) return true;
                }
            }
            return false;
        }

        static void DetectCpuTopology(out int physicalCores, out int logicalThreads, out bool isHybrid, out int pCores, out int eCores)
        {
            logicalThreads = Math.Max(1, Environment.ProcessorCount);
            physicalCores = Math.Max(1, logicalThreads / 2);
            isHybrid = false;
            pCores = physicalCores;
            eCores = 0;

            try
            {
                int len = 0;
                GetLogicalProcessorInformationEx(RelationProcessorCore, null, ref len);
                if (len <= 0 || len > 1024 * 1024) return;
                byte[] buf = new byte[len];
                if (!GetLogicalProcessorInformationEx(RelationProcessorCore, buf, ref len)) return;

                var effClasses = new List<byte>();
                int countedLogical = 0;
                int affinitySize = IntPtr.Size == 8 ? 16 : 12;
                int offset = 0;
                while (offset + 32 <= len)
                {
                    int rel = BitConverter.ToInt32(buf, offset);
                    int size = BitConverter.ToInt32(buf, offset + 4);
                    if (size < 32 || size > len - offset) return;
                    if (rel == RelationProcessorCore)
                    {
                        byte eff = buf[offset + 9];
                        ushort groupCount = BitConverter.ToUInt16(buf, offset + 30);
                        if (groupCount > (size - 32) / affinitySize) return;
                        int coreThreads = 0;
                        for (int g = 0; g < groupCount; g++)
                        {
                            int pos = offset + 32 + g * affinitySize;
                            if (pos + IntPtr.Size > offset + size) break;
                            ulong mask = IntPtr.Size == 8 ? BitConverter.ToUInt64(buf, pos) : (ulong)BitConverter.ToUInt32(buf, pos);
                            coreThreads += CountBits(mask);
                        }
                        if (coreThreads > 0)
                        {
                            effClasses.Add(eff);
                            countedLogical += coreThreads;
                        }
                    }
                    offset += size;
                }

                if (effClasses.Count > 0)
                {
                    physicalCores = effClasses.Count;
                    if (countedLogical > 0) logicalThreads = countedLogical;
                    byte minEff = effClasses[0];
                    byte maxEff = effClasses[0];
                    for (int i = 1; i < effClasses.Count; i++)
                    {
                        if (effClasses[i] < minEff) minEff = effClasses[i];
                        if (effClasses[i] > maxEff) maxEff = effClasses[i];
                    }
                    if (maxEff > minEff)
                    {
                        isHybrid = true;
                        int p = 0, e = 0;
                        for (int i = 0; i < effClasses.Count; i++)
                        {
                            if (effClasses[i] == maxEff) p++;
                            else e++;
                        }
                        pCores = p;
                        eCores = e;
                    }
                    else
                    {
                        isHybrid = false;
                        pCores = physicalCores;
                        eCores = 0;
                    }
                }
            }
            catch
            {
            }
        }

        public static string ShortenCpuName(string full)
        {
            if (string.IsNullOrWhiteSpace(full)) return "CPU " + Environment.ProcessorCount + "T";
            string s = Regex.Replace(full.Trim(), @"\s+", " ");
            s = s.Replace("6-Core Processor", "").Replace("8-Core Processor", "").Replace("12-Core Processor", "").Replace("16-Core Processor", "");
            if (s.StartsWith("AMD ", StringComparison.OrdinalIgnoreCase)) s = s.Substring(4);
            if (s.StartsWith("Intel(R) Core(TM) ", StringComparison.OrdinalIgnoreCase)) s = s.Substring("Intel(R) Core(TM) ".Length);
            if (s.StartsWith("12th Gen Intel(R) Core(TM) ", StringComparison.OrdinalIgnoreCase)) s = s.Substring("12th Gen Intel(R) Core(TM) ".Length);
            if (s.StartsWith("13th Gen Intel(R) Core(TM) ", StringComparison.OrdinalIgnoreCase)) s = s.Substring("13th Gen Intel(R) Core(TM) ".Length);
            if (s.StartsWith("14th Gen Intel(R) Core(TM) ", StringComparison.OrdinalIgnoreCase)) s = s.Substring("14th Gen Intel(R) Core(TM) ".Length);
            return s.Trim();
        }

        public static string ReadRuntimeVersion(string cinderRoot, out string hint)
        {
            // Display only. launch.ps1 remains the sole authority for startup checks.
            hint = UiLang.T("未能读取完整构建信息，请检查 Cinder\\BUILD.txt。", "Unable to read full build info. Please check Cinder\\BUILD.txt.");
            try
            {
                string file = Path.Combine(cinderRoot, "BUILD.txt");
                if (!File.Exists(file)) return UiLang.T("版本未知", "Unknown Build");
                string[] lines = File.ReadAllLines(file, Encoding.UTF8);
                string header = lines.FirstOrDefault() ?? "";
                var version = Regex.Match(header, @"\bv\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?\b");
                var commits = lines.Where(l => l.StartsWith("CINDER_COMMIT:", StringComparison.Ordinal)).ToArray();
                var hashes = lines.Where(l => l.StartsWith("cinder.exe SHA-256:", StringComparison.Ordinal)).ToArray();
                if (!version.Success || commits.Length != 1 || hashes.Length != 1) return UiLang.T("版本未知", "Unknown Build");
                string commit = commits[0].Substring("CINDER_COMMIT:".Length).Trim();
                string digest = hashes[0].Substring("cinder.exe SHA-256:".Length).Trim();
                if (commit.Length == 0 || !Regex.IsMatch(digest, @"\A[a-fA-F0-9]{64}\z")) return UiLang.T("版本未知", "Unknown Build");
                hint = UiLang.T("运行包：", "Package: ") + version.Value + Environment.NewLine
                    + UiLang.T("构建：", "Build: ") + commit
                    + Environment.NewLine + UiLang.T("程序 SHA-256（BUILD.txt 记录）", "Runtime SHA-256 (from BUILD.txt)")
                    + Environment.NewLine + digest;
                if (Regex.IsMatch(commit, @"\Av\d+\.\d+\.\d+\z") && version.Value == commit)
                    return UiLang.T("正式版 · ", "Release · ") + commit;
                if (commit == "next-r4-visual" && version.Value.EndsWith("-" + commit, StringComparison.Ordinal))
                    return UiLang.T("正式版 · R4", "Release · R4");
                Match rev = Regex.Match(commit, @"\Anext-r([1-9][0-9]{0,3})(?:-probe)?\z");
                if (rev.Success && version.Value.EndsWith("-" + commit, StringComparison.Ordinal))
                    return UiLang.T("日常版 · R", "Daily · R") + rev.Groups[1].Value;
                return UiLang.T("本地构建", "Local Build");
            }
            catch (IOException) { return UiLang.T("版本未知", "Unknown Build"); }
            catch (UnauthorizedAccessException) { return UiLang.T("版本未知", "Unknown Build"); }
        }

        static bool TryDetectPrimaryGpuDxgi(out string bestName, out ulong bestVram, out int bestScore, out bool uma)
        {
            uma = false;
            bestName = "";
            bestVram = 0;
            bestScore = int.MinValue;
            IDXGIFactory1 factory = null;
            try
            {
                Guid iid = new Guid("770aae78-f26f-4dba-a829-253c83d1b387");
                int hr = CreateDXGIFactory1(ref iid, out factory);
                if (hr != 0 || factory == null) return false;
                for (uint i = 0; i < 32; i++)
                {
                    IDXGIAdapter1 adapter = null;
                    try
                    {
                        if (factory.EnumAdapters1(i, out adapter) != 0 || adapter == null) break;
                        DXGI_ADAPTER_DESC1 desc;
                        if (adapter.GetDesc1(out desc) != 0) continue;
                        if ((desc.Flags & 2u) != 0) continue; // DXGI_ADAPTER_FLAG_SOFTWARE
                        string name = (desc.Description ?? "").Trim();
                        if (name.Length == 0) continue;
                        ulong vram = desc.DedicatedVideoMemory.ToUInt64();
                        ulong shared = desc.SharedSystemMemory.ToUInt64();
                        int score = ScoreGpuCandidate(name, vram, desc.VendorId, desc.DeviceId, shared);
                        if (score > bestScore || (score == bestScore && vram > bestVram))
                        {
                            bestScore = score;
                            bestName = name;
                            bestVram = vram;
                            uma = IsIntegratedGpu(name, vram, desc.VendorId, desc.DeviceId, shared);
                        }
                    }
                    finally
                    {
                        if (adapter != null) Marshal.ReleaseComObject(adapter);
                    }
                }
                return bestName.Length > 0 && bestScore > -500;
            }
            catch
            {
                return false;
            }
            finally
            {
                if (factory != null) Marshal.ReleaseComObject(factory);
            }
        }

        public static void DetectPrimaryGpu(out string fullName, out int vramGb)
        {
            bool uma;
            ulong bytes;
            DetectAdapter(out fullName, out vramGb, out uma, out bytes);
        }

        static void DetectAdapter(out string fullName, out int vramGb, out bool uma, out ulong bestVram)
        {
            fullName = "";
            vramGb = 0;

            string bestName;
            int bestScore;
            if (!TryDetectPrimaryGpuDxgi(out bestName, out bestVram, out bestScore, out uma))
            {
                bestName = "";
                bestVram = 0;
                bestScore = int.MinValue;

                try
                {
                    using (RegistryKey root = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"))
                    {
                        if (root != null)
                        {
                            foreach (string subName in root.GetSubKeyNames())
                            {
                                using (RegistryKey sub = root.OpenSubKey(subName))
                                {
                                    if (sub == null) continue;
                                    string desc = (sub.GetValue("DriverDesc") as string ?? "").Trim();
                                    if (desc.Length == 0) continue;

                                    ulong vram = ReadQwordOrDword(sub.GetValue("HardwareInformation.qwMemorySize"));
                                    if (vram == 0) vram = ReadQwordOrDword(sub.GetValue("HardwareInformation.MemorySize"));

                                    int score = ScoreGpuCandidate(desc, vram, 0);
                                    if (score > bestScore || (score == bestScore && vram > bestVram))
                                    {
                                        bestScore = score;
                                        bestName = desc;
                                        bestVram = vram;
                                    }
                                }
                            }
                        }
                    }
                }
                catch
                {
                }

                if (bestName.Length == 0 || bestScore < 0)
                {
                    string dispFallback = DetectDisplayDeviceFallback();
                    if (!string.IsNullOrEmpty(dispFallback) && (bestName.Length == 0 || ScoreGpuCandidate(dispFallback, 0, 0) > bestScore))
                    {
                        bestName = dispFallback;
                        bestVram = 0;
                    }
                }
                uma = IsIntegratedGpu(bestName, bestVram);
            }

            fullName = bestName;
            if (bestVram >= 512UL * 1024UL * 1024UL)
                vramGb = (int)Math.Max(1, Math.Round(bestVram / (1024.0 * 1024.0 * 1024.0)));
        }

        static string DetectDisplayDeviceFallback()
        {
            string bestName = "";
            int bestScore = int.MinValue;
            try
            {
                var dev = new DISPLAY_DEVICE();
                dev.cb = Marshal.SizeOf(typeof(DISPLAY_DEVICE));
                for (uint i = 0; EnumDisplayDevices(null, i, ref dev, 0); i++)
                {
                    string name = (dev.DeviceString ?? "").Trim();
                    if (name.Length > 0)
                    {
                        int score = ScoreGpuCandidate(name, 0, 0);
                        if ((dev.StateFlags & 4) != 0) score += 25;
                        if (score > bestScore)
                        {
                            bestScore = score;
                            bestName = name;
                        }
                    }
                    dev.cb = Marshal.SizeOf(typeof(DISPLAY_DEVICE));
                }
            }
            catch
            {
            }
            return bestName;
        }

        static ulong ReadQwordOrDword(object raw)
        {
            if (raw == null) return 0;
            if (raw is long) { long v = (long)raw; return v > 0 ? (ulong)v : 0; }
            if (raw is int) return unchecked((uint)(int)raw);
            if (raw is ulong) return (ulong)raw;
            if (raw is uint) return (uint)raw;
            var bytes = raw as byte[];
            if (bytes != null)
            {
                if (bytes.Length >= 8) return BitConverter.ToUInt64(bytes, 0);
                if (bytes.Length >= 4) return BitConverter.ToUInt32(bytes, 0);
            }
            return 0;
        }

        internal static bool IsIntegratedGpu(string name, ulong vramBytes, uint vendorId = 0,
            uint deviceId = 0, ulong sharedBytes = 0)
        {
            string lower = (name ?? "").ToLowerInvariant();
            if (vendorId == 0x1002 && (deviceId == 0x163f || deviceId == 0x1435)) return true;
            if (IsNvidia(lower) || lower.Contains("radeon pro") || Regex.IsMatch(lower, @"\brx\s*\d")) return false;
            if (lower.Contains("uhd graphics") || lower.Contains("hd graphics") || lower.Contains("iris")) return true;
            if (vendorId == 0x8086 || lower.Contains("intel"))
            {
                if (Regex.IsMatch(lower, @"\barc(?:\(tm\))?\s+(?:[ab]\d|pro)")) return false;
                if (lower.Contains("graphics")) return true;
            }
            if (Regex.IsMatch(lower, @"\b(steam deck|van gogh|vangogh|aerith|sephiroth|z1e?|8060s|8050s)\b")) return true;
            if (vendorId == 0x1002 || IsAmd(lower))
            {
                if (Regex.IsMatch(lower, @"\b(vega (3|6|7|8|10|11)|610m|660m|680m|740m|760m|780m|880m|890m)\b")
                    || lower.Contains("radeon(tm) graphics") || lower.Contains("radeon graphics")) return true;
            }
            // An unknown adapter or zero dedicated memory alone is inconclusive.
            return (vendorId == 0x1002 || vendorId == 0x8086) && sharedBytes >= (2UL << 30)
                && vramBytes < (512UL << 20);
        }

        internal static int ScoreGpuCandidate(string name, ulong vramBytes, uint vendorId = 0,
            uint deviceId = 0, ulong sharedBytes = 0)
        {
            string lower = (name ?? "").ToLowerInvariant();
            for (int i = 0; i < VirtualKeywords.Length; i++)
            {
                if (lower.Contains(VirtualKeywords[i])) return -1000;
            }
            int score = 0;
            if (vramBytes >= 4UL * 1024UL * 1024UL * 1024UL) score += 300;
            else if (vramBytes >= 2UL * 1024UL * 1024UL * 1024UL) score += 160;
            else if (vramBytes >= 512UL * 1024UL * 1024UL) score += 60;

            if (lower.Contains("rtx") || lower.Contains("gtx") || lower.Contains("rx ") ||
                lower.Contains("arc(tm) a") || lower.Contains("arc(tm) b") || lower.Contains("arc a") || lower.Contains("arc b") || lower.Contains("arc pro") ||
                lower.Contains("radeon pro") || lower.Contains("quadro") || lower.Contains("firepro"))
                score += 220;
            else if (lower.Contains("radeon") || lower.Contains("geforce") || lower.Contains("arc "))
                score += 80;

            if (vendorId == 0x1002 || vendorId == 0x10DE || vendorId == 0x8086 ||
                lower.Contains("nvidia") || lower.Contains("amd") || lower.Contains("intel"))
                score += 40;

            // Above the -500 fallback threshold, below even an unscored discrete adapter.
            if (IsIntegratedGpu(lower, vramBytes, vendorId, deviceId, sharedBytes)) return -450 + score / 2;
            return score;
        }

        public static bool IsNvidia(string gpu)
        {
            string u = (gpu ?? "").ToUpperInvariant();
            return u.Contains("NVIDIA") || u.Contains("GEFORCE") || u.Contains("RTX") || u.Contains("GTX");
        }

        public static bool IsAmd(string gpu)
        {
            string u = (gpu ?? "").ToUpperInvariant();
            return u.Contains("AMD") || u.Contains("RADEON") || u.Contains("RX ");
        }

        public static bool IsIntelGpu(string gpu)
        {
            string u = (gpu ?? "").ToUpperInvariant();
            return u.Contains("INTEL") || u.Contains("ARC ");
        }

        static int ParseRxSeries(string gpu)
        {
            if (!IsAmd(gpu)) return 0;
            Match m = Regex.Match((gpu ?? "").ToUpperInvariant(), @"\bRX\s*([0-9]{4})");
            int n;
            return m.Success && int.TryParse(m.Groups[1].Value, NumberStyles.Integer, CultureInfo.InvariantCulture, out n) ? n : 0;
        }

        public static bool IsRdna2(string gpu) { int n = ParseRxSeries(gpu); return n >= 6000 && n < 7000; }
        public static bool IsRdna3(string gpu) { int n = ParseRxSeries(gpu); return n >= 7000 && n < 8000; }
        public static bool IsRdna4(string gpu) { int n = ParseRxSeries(gpu); return n >= 9000; }
        public static bool IsLowVram(int vramGb) { return vramGb > 0 && vramGb <= 10; }

        public static string DetectGpuVendor(string gpu)
        {
            if (IsAmd(gpu)) return "AMD";
            if (IsNvidia(gpu)) return "NVIDIA";
            if (IsIntelGpu(gpu)) return "Intel";
            return "Other";
        }

        public static string DetectGpuArch(string gpu)
        {
            if (IsRdna4(gpu)) return "RDNA4";
            if (IsRdna3(gpu)) return "RDNA3";
            if (IsRdna2(gpu)) return "RDNA2";
            int rx = ParseRxSeries(gpu);
            if (rx >= 5000 && rx < 6000) return "RDNA1";
            if (IsNvidia(gpu))
            {
                string u = (gpu ?? "").ToUpperInvariant();
                if (u.Contains("RTX")) return "RTX";
                if (u.Contains("GTX")) return "GTX";
                return "NVIDIA";
            }
            if (IsIntelGpu(gpu))
                return Regex.IsMatch(gpu ?? "", @"\bARC(?:\(TM\))?\s", RegexOptions.IgnoreCase | RegexOptions.CultureInvariant) ? "Arc" : "iGPU";
            return "GPU";
        }

        public static HardwareProfile DetectHardwareProfile()
        {
            string cpuName, cpuVendor, gpuName;
            int phys, threads, pCores, eCores, vramGb;
            bool hybrid;
            DetectCpuDetails(out cpuName, out cpuVendor, out phys, out threads, out hybrid, out pCores, out eCores);
            int ramGb = DetectTotalRamGb();
            bool uma;
            ulong dedicated;
            DetectAdapter(out gpuName, out vramGb, out uma, out dedicated);
            Size display = PrimaryDisplayPixels();
            return BuildHardwareProfile(cpuName, cpuVendor, phys, threads, hybrid, pCores, eCores, ramGb, gpuName, vramGb, display.Width, display.Height, uma, dedicated);
        }

        public static HardwareProfile BuildHardwareProfile(
            string cpuName, string cpuVendor, int physicalCores, int logicalThreads,
            bool isHybrid, int pCores, int eCores,
            int ramGb, string gpuName, int vramGb, int displayW, int displayH, bool? uma = null, ulong? dedicated = null)
        {
            string vendorCpu = string.IsNullOrWhiteSpace(cpuVendor) ? DetectCpuVendor(cpuName, "") : cpuVendor;
            return new HardwareProfile(
                cpuName ?? "", vendorCpu, physicalCores, logicalThreads, isHybrid, pCores, eCores,
                ramGb, gpuName ?? "", vramGb, displayW, displayH, uma, dedicated);
        }

        public static string ShortenGpuName(string full)
        {
            if (string.IsNullOrWhiteSpace(full)) return UiLang.T("未知显卡", "Unknown GPU");
            string s = full.Trim();
            if (s.Length > 18)
            {
                if (s.StartsWith("NVIDIA GeForce ", StringComparison.OrdinalIgnoreCase))
                    s = s.Substring("NVIDIA GeForce ".Length);
                else if (s.StartsWith("AMD Radeon ", StringComparison.OrdinalIgnoreCase))
                    s = s.Substring("AMD Radeon ".Length);
                else if (s.StartsWith("Intel(R) ", StringComparison.OrdinalIgnoreCase))
                    s = "Intel " + s.Substring("Intel(R) ".Length);
            }
            return s.Trim();
        }
    }

    enum LowSpecTier { None, HandheldUma, ExtremeVram, BalancedLowVram, LowRamOrWeakCpu }

    sealed class HardwareProfile
    {
        public readonly string CpuName;
        public readonly string CpuVendor;
        public readonly int PhysicalCores;
        public readonly int LogicalThreads;
        public readonly bool IsHybridCpu;
        public readonly int PCores;
        public readonly int ECores;
        public readonly int RamGb;
        public readonly string GpuName;
        public readonly string GpuVendor;
        public readonly string GpuArch;
        public readonly int VramGb;
        public readonly int DisplayWidth;
        public readonly int DisplayHeight;
        public readonly string Fingerprint;
        public readonly bool IsUma;
        public readonly ulong DedicatedBytes;
        public LowSpecTier Tier
        {
            get
            {
                if (IsUma)
                    return (RamGb > 0 && RamGb <= 24) ||
                        (DisplayWidth > 0 && DisplayHeight > 0 && DisplayWidth <= 1280 && DisplayHeight <= 800)
                        ? LowSpecTier.HandheldUma : LowSpecTier.None;
                if (DedicatedBytes == 0 || string.IsNullOrWhiteSpace(GpuName)) return LowSpecTier.None;
                if (DedicatedBytes <= (6UL << 30)) return LowSpecTier.ExtremeVram;
                if (DedicatedBytes <= (8UL << 30)) return LowSpecTier.BalancedLowVram;
                if ((RamGb > 0 && RamGb <= 16) || (PhysicalCores > 0 && PhysicalCores <= 6)
                    || (LogicalThreads > 0 && LogicalThreads <= 12)) return LowSpecTier.LowRamOrWeakCpu;
                return LowSpecTier.None;
            }
        }

        public bool IsAmdGpu { get { return GpuVendor == "AMD"; } }
        public bool IsNvidiaGpu { get { return GpuVendor == "NVIDIA"; } }
        public bool IsIntelGpu { get { return GpuVendor == "Intel"; } }
        public bool IsRdna2 { get { return GpuArch == "RDNA2"; } }
        public bool IsRdna3 { get { return GpuArch == "RDNA3"; } }
        public bool IsRdna4 { get { return GpuArch == "RDNA4"; } }
        public bool HasValidHardware { get { return LogicalThreads > 0 && RamGb > 0 && !string.IsNullOrWhiteSpace(GpuName); } }

        public string DisplayTierLabel
        {
            get
            {
                if (DisplayWidth >= 3440 || DisplayHeight >= 2160) return "4K";
                if (DisplayWidth >= 2560 || DisplayHeight >= 1440) return "1440p";
                if ((IsUma || Tier != LowSpecTier.None) && DisplayWidth > 0 && DisplayHeight > 0 && DisplayHeight < 1080)
                    return DisplayHeight + "p";
                if (DisplayWidth > 0 && DisplayHeight > 0) return "1080p";
                return UiLang.T("未知", "Unknown");
            }
        }

        public string CpuTopologyShort
        {
            get
            {
                string corePart = PhysicalCores > 0
                    ? (PhysicalCores.ToString(CultureInfo.InvariantCulture) + "C/" + LogicalThreads.ToString(CultureInfo.InvariantCulture) + "T")
                    : (LogicalThreads.ToString(CultureInfo.InvariantCulture) + "T");
                if (IsHybridCpu)
                {
                    if (PCores > 0 && ECores > 0)
                        return corePart + " " + PCores + "P+" + ECores + "E";
                    return corePart + " " + UiLang.T("混合", "Hybrid");
                }
                return corePart;
            }
        }

        public string ShortSummary()
        {
            string gpuPart = (GpuVendor == "AMD" && GpuArch.StartsWith("RDNA", StringComparison.Ordinal))
                ? (GpuArch + " " + (VramGb > 0 ? VramGb + " GB" : ""))
                : (HardwareInfo.ShortenGpuName(GpuName) + (VramGb > 0 ? " " + VramGb + " GB" : ""));
            if (IsUma) gpuPart = HardwareInfo.ShortenGpuName(GpuName) + " UMA";
            string dispPart = DisplayWidth > 0 && DisplayHeight > 0 ? DisplayTierLabel : "";
            var parts = new List<string> { CpuTopologyShort };
            if (RamGb > 0) parts.Add(RamGb + " GB RAM");
            if (!string.IsNullOrWhiteSpace(gpuPart)) parts.Add(gpuPart.Trim());
            if (!string.IsNullOrEmpty(dispPart)) parts.Add(dispPart);
            return string.Join(" · ", parts);
        }

        public HardwareProfile(
            string cpuName, string cpuVendor, int physicalCores, int logicalThreads,
            bool isHybridCpu, int pCores, int eCores,
            int ramGb, string gpuName, int vramGb,
            int displayWidth, int displayHeight, bool? uma = null, ulong? dedicated = null)
        {
            CpuName = cpuName ?? "";
            CpuVendor = cpuVendor == "Intel" || cpuVendor == "AMD" ? cpuVendor : "Other";
            PhysicalCores = Math.Max(0, physicalCores);
            LogicalThreads = Math.Max(0, logicalThreads);
            IsHybridCpu = isHybridCpu;
            PCores = Math.Max(0, pCores);
            ECores = Math.Max(0, eCores);
            RamGb = Math.Max(0, ramGb);
            GpuName = gpuName ?? "";
            GpuVendor = HardwareInfo.DetectGpuVendor(GpuName);
            GpuArch = HardwareInfo.DetectGpuArch(GpuName);
            VramGb = Math.Max(0, vramGb);
            DedicatedBytes = dedicated ?? ((ulong)VramGb << 30);
            IsUma = uma ?? HardwareInfo.IsIntegratedGpu(GpuName, DedicatedBytes);
            DisplayWidth = Math.Max(0, displayWidth);
            DisplayHeight = Math.Max(0, displayHeight);

            // Privacy-safe desensitized summary ONLY: never includes machine name, user name, or serial numbers.
            string cpuSeg = CpuVendor + "-" + PhysicalCores.ToString(CultureInfo.InvariantCulture) + "C"
                + LogicalThreads.ToString(CultureInfo.InvariantCulture) + "T" + (IsHybridCpu ? "-Hybrid" : "");
            string ramSeg = RamGb.ToString(CultureInfo.InvariantCulture) + "GB";
            string gpuSeg = GpuVendor + "-" + GpuArch + "-" + VramGb.ToString(CultureInfo.InvariantCulture) + "GB";
            if (IsUma) gpuSeg += "-UMA";
            string dispSeg = (DisplayWidth > 0 && DisplayHeight > 0)
                ? (DisplayWidth.ToString(CultureInfo.InvariantCulture) + "x" + DisplayHeight.ToString(CultureInfo.InvariantCulture))
                : "0x0";
            Fingerprint = cpuSeg + "|" + ramSeg + "|" + gpuSeg + "|" + dispSeg;
        }
    }

    sealed class HardwareAdaptivePlan
    {
        public HardwareProfile Profile;
        public string ConsoleMode; // "x", "s", or null
        public string RecommendedPresetId;
        public readonly Dictionary<string, string> Options = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        public readonly Dictionary<string, string> RecommendedPicture = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        public readonly List<string> ReasonsZh = new List<string>();
        public readonly List<string> ReasonsEn = new List<string>();

        public List<string> Reasons { get { return UiLang.IsEnglish ? ReasonsEn : ReasonsZh; } }
    }

    static class HardwareAdaptiveAdvisor
    {
        public static HardwareAdaptivePlan BuildPlan(HardwareProfile hw, bool hasXeFg, bool hasXeSr)
        {
            var plan = new HardwareAdaptivePlan
            {
                Profile = hw,
                RecommendedPresetId = F10SettingsCatalog.RecommendedPresetId(hw.IsUma ? 0 : hw.VramGb, hw.RamGb, hw.LogicalThreads)
            };
            var opt = plan.Options;
            var pic = plan.RecommendedPicture;

            // Common safety guardrails (never enable neural_rendering, DRED, or place_values automatically).
            opt["d3d12_dred"] = "off";
            opt["neural_rendering"] = "off";
            opt["place_values"] = "off";

            // 1. CPU dimension
            bool smallCpu = !hw.IsHybridCpu && hw.LogicalThreads > 0 && hw.LogicalThreads <= 12;
            opt["title_priority_max"] = smallCpu ? "auto" : "off";
            opt["preload_threads"] = "default";
            opt["dstorage_priority"] = "auto";
            opt["subrender_order"] = "on";
            opt["subrender_tls_cache"] = "on";
            opt["async_gamesave"] = "on";
            opt["opt_occlusion"] = "auto";
            opt["sound_threads"] = "on";
            if (hw.IsHybridCpu)
            {
                plan.ReasonsZh.Add("[CPU] 混合大小核（" + hw.CpuTopologyShort + "）：关闭 title_priority_max，交由引擎 P 核自动拓扑绑核与自动线程分配。");
                plan.ReasonsEn.Add("[CPU] Hybrid P+E topology (" + hw.CpuTopologyShort + "): title_priority_max=off to avoid conflicts with automatic P-core placement and auto threads.");
            }
            else if (smallCpu)
            {
                plan.ReasonsZh.Add("[CPU] ≤12 逻辑线程（" + hw.CpuTopologyShort + "）：title_priority_max=auto 与自动 DirectStorage 优先级，减轻后台争抢与流式卡顿。");
                plan.ReasonsEn.Add("[CPU] <=12 logical threads (" + hw.CpuTopologyShort + "): title_priority_max=auto and auto DirectStorage priority to curb thread starvation.");
            }
            else
            {
                plan.ReasonsZh.Add("[CPU] 多线程（" + hw.CpuTopologyShort + "）：title_priority_max=off，预编译与录制线程交由引擎自动调度。");
                plan.ReasonsEn.Add("[CPU] High-thread CPU (" + hw.CpuTopologyShort + "): title_priority_max=off with automatic preload/recording thread scaling.");
            }

            // 2. RAM dimension (combined with VRAM safety)
            bool lowVram = hw.Tier == LowSpecTier.ExtremeVram || hw.Tier == LowSpecTier.BalancedLowVram;
            bool midVram = !hw.IsUma && hw.VramGb > 8 && hw.VramGb < 16;
            bool highVram = !hw.IsUma && hw.VramGb >= 16;
            if (hw.RamGb > 0 && hw.RamGb <= 16)
            {
                opt["kept_mips_mb"] = lowVram || hw.IsUma ? "default" : "1024";
                opt["dstorage_staging_mb"] = "64";
                opt["low_ram_guard"] = "on";
                opt["warm_compute"] = "off";
                pic["keep_graphics_pipelines"] = "default";
                plan.ReasonsZh.Add("[内存] ≤16 GB（" + hw.RamGb + " GB）：限制纹理常驻与 64 MiB 暂存并开启低内存保护，防止 Commit 溢出。");
                plan.ReasonsEn.Add("[RAM] <=16 GB (" + hw.RamGb + " GB): cap kept mips, use 64 MiB DirectStorage staging, enable low-RAM guard to prevent commit exhaustion.");
            }
            else if (hw.RamGb >= 48)
            {
                opt["kept_mips_mb"] = highVram && hw.VramGb >= 20 ? "3072" : (highVram ? "2048" : (midVram ? "1024" : "default"));
                opt["dstorage_staging_mb"] = "128";
                opt["low_ram_guard"] = lowVram ? "on" : "off";
                opt["warm_compute"] = highVram ? "on" : "off";
                pic["keep_graphics_pipelines"] = hw.RamGb >= 64 ? "on" : "default";
                plan.ReasonsZh.Add(hw.RamGb >= 64
                    ? "[内存] ≥64 GB（" + hw.RamGb + " GB）：128 MiB 暂存 + 大容量纹理常驻，可启用常驻图形管线。"
                    : "[内存] 48 GB 档（" + hw.RamGb + " GB）：128 MiB 暂存 + 高纹理常驻（全量常驻管线建议 ≥64 GB）。");
                plan.ReasonsEn.Add(hw.RamGb >= 64
                    ? "[RAM] >=64 GB (" + hw.RamGb + " GB): 128 MiB staging, generous kept mips, Keep Graphics Pipelines supported."
                    : "[RAM] 48 GB tier (" + hw.RamGb + " GB): 128 MiB staging and high kept mips (Keep Graphics Pipelines recommended at >=64 GB).");
            }
            else
            {
                opt["kept_mips_mb"] = highVram ? "2048" : (midVram ? "1024" : "default");
                opt["dstorage_staging_mb"] = "128";
                opt["low_ram_guard"] = lowVram ? "on" : "off";
                opt["warm_compute"] = (highVram && (hw.RamGb >= 24 || hw.RamGb == 0)) ? "on" : "off";
                pic["keep_graphics_pipelines"] = "default";
                plan.ReasonsZh.Add("[内存] 24–32 GB 档（" + (hw.RamGb > 0 ? hw.RamGb + " GB" : "默认") + "）：128 MiB 流式暂存，纹理常驻 " + opt["kept_mips_mb"] + "，常驻图形管线保持默认防 Commit 飙升。");
                plan.ReasonsEn.Add("[RAM] 24-32 GB tier (" + (hw.RamGb > 0 ? hw.RamGb + " GB" : "default") + "): 128 MiB staging, kept_mips_mb=" + opt["kept_mips_mb"] + ", keep_graphics_pipelines=default for commit headroom.");
            }

            // 3. GPU vendor & architecture dimension
            if (hw.IsAmdGpu)
            {
                opt["gpu_queue"] = "single";
                opt["rdna_opt"] = "on";
                opt["smh_opt"] = "on";
                opt["copy_enhanced_barrier"] = "auto";
                opt["retire_hold_heaps"] = "auto";
                opt["rt_stage_post_build"] = "auto";
                opt["amd_fast_fp"] = "auto";
                opt["native_fp16"] = "auto";
                opt["amd_plain_branches"] = "on";
                opt["gi_reflect_fix"] = "on";
                opt["fsr_version"] = "auto";
                opt["clean_shadows"] = "auto";
                opt["rdna3_wire_no_conservative"] = hw.IsRdna3 ? "auto" : "off";
                opt["rdna3_lod_crossfade"] = "off";
                opt["dlss_preset"] = "auto";
                opt["dlss_bias_mask"] = "auto";
                opt["fg_backend"] = "auto";
                opt["mfg_unlocker"] = "auto";
                opt["driver_cache_warm"] = "auto";

                pic["upscaler"] = "fsr";
                pic["frame_generator"] = hasXeFg ? "xess" : "fsr";
                pic["frame_generation"] = "2x";

                if (hw.IsRdna3 && hw.Tier == LowSpecTier.None && !hw.IsUma)
                {
                    plan.ReasonsZh.Add("[显卡] AMD RDNA 3（" + HardwareInfo.ShortenGpuName(hw.GpuName) + "）：单队列 + RDNA/SMH 优化 + RDNA3 线缆防挂起 (auto)，引擎内置镜头预通跳过与防掉驱护栏保持开启；推荐 FSR 3.1 + XeSS-FG 2×。");
                    plan.ReasonsEn.Add("[GPU] AMD RDNA 3 (" + HardwareInfo.ShortenGpuName(hw.GpuName) + "): single queue, RDNA/SMH packs, rdna3_wire_no_conservative=auto, built-in lens-prepass skip & anti-TDR guardrails intact; FSR 3.1 + XeSS-FG 2x suggested.");
                }
                else if (hw.IsRdna4)
                {
                    plan.ReasonsZh.Add("[显卡] AMD RDNA 4（" + HardwareInfo.ShortenGpuName(hw.GpuName) + "）：单队列 + RDNA/SMH 优化 + 自动 FSR 4 与阴影防块状保护，禁用不兼容的 RDNA3/小显存别名开关。");
                    plan.ReasonsEn.Add("[GPU] AMD RDNA 4 (" + HardwareInfo.ShortenGpuName(hw.GpuName) + "): single queue, RDNA/SMH packs, auto FSR 4 & clean shadows, RDNA3/small-VRAM alias switches kept off.");
                }
                else
                {
                    plan.ReasonsZh.Add("[显卡] AMD Radeon（" + HardwareInfo.ShortenGpuName(hw.GpuName) + "）：单队列 + RDNA/SMH 优化 + 自动 RDNA 2 RT 暂存与屏障保护，推荐 FSR。");
                    plan.ReasonsEn.Add("[GPU] AMD Radeon (" + HardwareInfo.ShortenGpuName(hw.GpuName) + "): single queue, RDNA/SMH packs, auto RDNA 2 RT staging & barrier guards; FSR suggested.");
                }
            }
            else if (hw.IsNvidiaGpu)
            {
                opt["gpu_queue"] = "default";
                opt["rdna3_wire_no_conservative"] = "off";
                opt["rdna3_lod_crossfade"] = "off";
                opt["dlss_preset"] = "auto";
                opt["dlss_bias_mask"] = "auto";
                opt["fg_backend"] = "auto";
                opt["mfg_unlocker"] = "auto";
                opt["driver_cache_warm"] = "auto";
                opt["clean_shadows"] = "auto";
                pic["upscaler"] = "dlss";
                pic["frame_generator"] = "dlss";
                pic["frame_generation"] = "2x";
                plan.ReasonsZh.Add("[显卡] NVIDIA（" + HardwareInfo.ShortenGpuName(hw.GpuName) + "）：默认多队列 + 自动 DLSS/FG 后端与驱动缓存探测。");
                plan.ReasonsEn.Add("[GPU] NVIDIA (" + HardwareInfo.ShortenGpuName(hw.GpuName) + "): default queues, auto DLSS/FG backend, and NVIDIA DXCache warm probe.");
            }
            else if (hw.IsIntelGpu)
            {
                opt["gpu_queue"] = "default";
                opt["rdna3_wire_no_conservative"] = "off";
                opt["rdna3_lod_crossfade"] = "off";
                opt["clean_shadows"] = "auto";
                pic["upscaler"] = hasXeSr ? "xess" : "fsr";
                pic["frame_generator"] = hasXeFg ? "xess" : "fsr";
                pic["frame_generation"] = "2x";
                plan.ReasonsZh.Add("[显卡] Intel（" + HardwareInfo.ShortenGpuName(hw.GpuName) + "）：默认多队列，优先 XeSS / FSR 安全路径。");
                plan.ReasonsEn.Add("[GPU] Intel (" + HardwareInfo.ShortenGpuName(hw.GpuName) + "): default queues with safe XeSS / FSR upscaling path.");
            }
            else
            {
                opt["rdna3_wire_no_conservative"] = "off";
                opt["rdna3_lod_crossfade"] = "off";
            }

            // 4. VRAM & Display dimension
            if (highVram)
            {
                plan.ConsoleMode = "x";
                opt["pack_copies"] = "off";
                opt["residency_alias_pool"] = "off";
                opt["vram_reserve"] = "auto";
                opt["tex_block_mb"] = "default";
                opt["alias_tiled_amd"] = "off";
                opt["alias_overlap_limit"] = "default";
                opt["rt_compact_prebuilt"] = "off";
                pic["upscaler_mode"] = "quality";
            }
            else if (midVram)
            {
                plan.ConsoleMode = hw.VramGb >= 12 ? "x" : "s";
                opt["pack_copies"] = "off";
                opt["residency_alias_pool"] = "off";
                opt["vram_reserve"] = "auto";
                opt["tex_block_mb"] = "default";
                opt["alias_tiled_amd"] = "off";
                opt["alias_overlap_limit"] = "default";
                opt["rt_compact_prebuilt"] = "off";
                pic["upscaler_mode"] = hw.DisplayWidth >= 3440 ? "balanced" : "quality";
            }
            else if (lowVram)
            {
                plan.ConsoleMode = "s";
                opt["pack_copies"] = hw.IsAmdGpu ? "on" : "off";
                opt["residency_alias_pool"] = hw.IsAmdGpu ? "on" : "off";
                opt["vram_reserve"] = "auto";
                opt["tex_block_mb"] = (hw.IsAmdGpu && !hw.IsRdna4) ? "auto" : "default";
                opt["alias_tiled_amd"] = (hw.IsAmdGpu && !hw.IsRdna4) ? "auto" : "off";
                opt["alias_overlap_limit"] = "default";
                opt["rt_compact_prebuilt"] = "off";
                pic["upscaler_mode"] = hw.DisplayWidth >= 3440 ? "performance" : "balanced";
            }
            else
            {
                opt["vram_reserve"] = "auto";
            }

            if (hw.Tier != LowSpecTier.None)
                AddLowSpecAdvice(plan, hw.Tier);
            else if (hw.IsUma)
            {
                pic["frame_generation"] = "off";
                plan.ReasonsZh.Add("[UMA] 共享内存不等于独显容量，先测实帧，再决定是否开启帧生成。");
                plan.ReasonsEn.Add("[UMA] Shared memory is not a VRAM budget. Measure base FPS before enabling FG.");
            }
            if (!hw.IsUma && hw.VramGb > 0)
            {
                string presetTitle = F10SettingsCatalog.BuildRenderPreset(plan.RecommendedPresetId).Title;
                string dispText = hw.DisplayWidth > 0 && hw.DisplayHeight > 0
                    ? (hw.DisplayWidth + "×" + hw.DisplayHeight + " (" + hw.DisplayTierLabel + ")")
                    : UiLang.T("未探测", "Unknown");
                plan.ReasonsZh.Add("[显存/显示] " + hw.VramGb + " GB 显存 · " + dispText + "：推荐运行模式 Series " + (plan.ConsoleMode == "s" ? "S" : "X") + "，推荐画质方案「" + presetTitle + "」。");
                plan.ReasonsEn.Add("[VRAM/Display] " + hw.VramGb + " GB VRAM · " + dispText + ": Series " + (plan.ConsoleMode == "s" ? "S" : "X") + " mode, suggested preset " + presetTitle + ".");
            }

            return plan;
        }
        // Quick picks only touch the options listed in their review. Keep resolution,
        // upscaler, vendor backend, input and streaming/card budgets independent.
        public static HardwareAdaptivePlan LowSpecPlan(HardwareProfile hw, LowSpecTier tier)
        {
            var plan = new HardwareAdaptivePlan { Profile = hw };
            AddLowSpecAdvice(plan, tier);
            if (plan.ConsoleMode == "s") plan.Options["console_preset"] = "series-s";
            if (tier == LowSpecTier.ExtremeVram) plan.Options["texevents_soft_mb"] = "128";
            return plan;
        }

        static void AddLowSpecAdvice(HardwareAdaptivePlan plan, LowSpecTier tier)
        {
            HardwareProfile hw = plan.Profile;
            var opt = plan.Options;
            bool handheld = tier == LowSpecTier.HandheldUma;
            bool overlay = tier == LowSpecTier.LowRamOrWeakCpu;
            if (!overlay)
            {
                plan.ConsoleMode = "s";
                plan.RecommendedPresetId = "series-s";
                opt["rt_reflections"] = opt["rt_lighting"] = opt["rt_shadows"] = "off";
                opt["sun_atlas"] = "off";
                opt["kept_mips_mb"] = "default";
                if (!handheld && !hw.IsUma && hw.IsAmdGpu &&
                    (hw.Tier == LowSpecTier.ExtremeVram || hw.Tier == LowSpecTier.BalancedLowVram))
                {
                    opt["pack_copies"] = opt["residency_alias_pool"] = "on";
                    opt["tex_block_mb"] = hw.IsRdna4 ? "default" : "auto";
                }
            }
            if (overlay || handheld || (hw.RamGb > 0 && hw.RamGb <= 16))
            {
                opt["low_ram_guard"] = "on";
                opt["dstorage_staging_mb"] = "64";
                opt["warm_compute"] = "off";
                if (overlay || (hw.RamGb > 0 && hw.RamGb <= 12)) opt["preload_threads"] = "3";
                if (overlay || handheld)
                {
                    opt["title_priority_max"] = hw.IsHybridCpu ? "off" : "auto";
                    opt["wait_spin_us"] = "0";
                }
            }
            plan.RecommendedPicture["frame_generation"] = "off";
            plan.RecommendedPicture["frame_rate"] = "30";
            plan.ReasonsZh.Add("低配建议：先关闭帧生成，以 30 实帧为目标，保留当前分辨率。4 GB 仅尝试兼容，不保证流畅。");
            plan.ReasonsEn.Add("Start with FG off and a 30 FPS cap. Resolution is preserved. Smooth play is not guaranteed at 4 GB.");
        }
    }

    static class Theme
    {
        public static readonly Color BgSidebar = Color.FromArgb(11, 15, 23);
        public static readonly Color BgCanvas = Color.FromArgb(14, 19, 29);
        public static readonly Color BgSurface = Color.FromArgb(23, 31, 46);
        public static readonly Color BgSurfaceAlt = Color.FromArgb(28, 37, 56);
        public static readonly Color BgRowAlt = Color.FromArgb(17, 24, 37);
        public static readonly Color BgField = Color.FromArgb(11, 16, 26);
        public static readonly Color BgFieldHover = Color.FromArgb(31, 42, 64);
        public static readonly Color BgFooter = Color.FromArgb(11, 16, 24);

        public static readonly Color BorderSubtle = Color.FromArgb(45, 58, 81);
        public static readonly Color BorderControl = Color.FromArgb(66, 85, 112);
        public static readonly Color BorderFocus = Color.FromArgb(62, 228, 188);

        public static readonly Color InkPrimary = Color.FromArgb(242, 246, 252);
        public static readonly Color InkSecondary = Color.FromArgb(182, 197, 219);
        public static readonly Color InkMuted = Color.FromArgb(145, 163, 189);

        public static readonly Color Accent = Color.FromArgb(62, 228, 188);
        public static readonly Color AccentCyan = Color.FromArgb(41, 201, 216);
        public static readonly Color AccentHover = Color.FromArgb(96, 238, 205);
        public static readonly Color AccentPress = Color.FromArgb(46, 192, 158);
        public static readonly Color AccentSoft = Color.FromArgb(18, 54, 54);
        public static readonly Color AccentBorder = Color.FromArgb(46, 138, 118);
        public static readonly Color AccentInk = Color.FromArgb(8, 24, 22);

        public static readonly Color Danger = Color.FromArgb(235, 87, 112);
        public static readonly Color DangerHover = Color.FromArgb(248, 110, 133);
        public static readonly Color DangerPress = Color.FromArgb(204, 64, 89);
        public static readonly Color DangerSoft = Color.FromArgb(58, 24, 34);
        public static readonly Color DangerBorder = Color.FromArgb(138, 54, 74);

        public static readonly Color WarnBg = Color.FromArgb(56, 39, 24);
        public static readonly Color WarnText = Color.FromArgb(255, 184, 92);
        public static readonly Color WarnBorder = Color.FromArgb(124, 84, 38);
        public static readonly Color InfoBg = Color.FromArgb(20, 42, 68);
        public static readonly Color InfoText = Color.FromArgb(110, 193, 255);

        static readonly Dictionary<int, SolidBrush> BrushCache = new Dictionary<int, SolidBrush>();
        static readonly Dictionary<string, Font> FontCache = new Dictionary<string, Font>();

        public static SolidBrush Brush(Color color)
        {
            int key = color.ToArgb();
            SolidBrush brush;
            if (!BrushCache.TryGetValue(key, out brush))
            {
                brush = new SolidBrush(color);
                BrushCache[key] = brush;
            }
            return brush;
        }

        public static Font CachedFont(FontFamily family, float size, FontStyle style)
        {
            string key = (family != null ? family.Name : "") + "|" + size.ToString("0.##", CultureInfo.InvariantCulture) + "|" + (int)style;
            Font cached;
            if (!FontCache.TryGetValue(key, out cached))
            {
                cached = new Font(family ?? FontFamily.GenericSansSerif, size, style);
                FontCache[key] = cached;
            }
            return cached;
        }

        public static Color LerpColor(Color a, Color b, float t)
        {
            if (t <= 0f) return a;
            if (t >= 1f) return b;
            int r = (int)Math.Round(a.R + (b.R - a.R) * t);
            int g = (int)Math.Round(a.G + (b.G - a.G) * t);
            int bl = (int)Math.Round(a.B + (b.B - a.B) * t);
            return Color.FromArgb(r, g, bl);
        }

        public static Color SampleParentColor(Control child)
        {
            if (child == null || child.Parent == null) return BgSurface;
            var card = child.Parent as CardPanel;
            if (card != null)
            {
                Color? bottomColor = card.GradientBottomColor;
                if (bottomColor.HasValue && card.Height > 0)
                {
                    float centerY = child.Top + child.Height * 0.5f;
                    float t = centerY / card.Height;
                    if (t < 0f) t = 0f;
                    if (t > 1f) t = 1f;
                    return LerpColor(card.FillColor, bottomColor.Value, t);
                }
                return card.FillColor;
            }
            return child.Parent.BackColor;
        }

        public static void PaintParentBackground(Control child, Graphics g)
        {
            if (child == null || g == null) return;
            Rectangle client = child.ClientRectangle;
            if (client.Width <= 0 || client.Height <= 0) return;

            var card = child.Parent as CardPanel;
            if (card != null)
            {
                Color? bottomColor = card.GradientBottomColor;
                if (bottomColor.HasValue && card.Width > 1 && card.Height > 1)
                {
                    var gradRect = new Rectangle(-child.Left, -child.Top, card.Width - 1, card.Height - 1);
                    using (var grad = new LinearGradientBrush(gradRect, card.FillColor, bottomColor.Value, LinearGradientMode.Vertical))
                    {
                        grad.WrapMode = WrapMode.TileFlipXY;
                        g.FillRectangle(grad, client);
                    }
                }
                else
                {
                    using (var fill = new SolidBrush(card.FillColor))
                        g.FillRectangle(fill, client);
                }
                return;
            }

            Color parentBg = child.Parent != null ? child.Parent.BackColor : BgSurface;
            using (var clear = new SolidBrush(parentBg))
                g.FillRectangle(clear, client);
        }

        public static void DrawTopAccentStrip(Graphics g, int width, int height)
        {
            if (width <= 0 || height <= 0) return;
            g.FillRectangle(Brush(Accent), 0, 0, width, height);
        }

        public static GraphicsPath CreateRoundRect(Rectangle rect, int radius)
        {
            var path = new GraphicsPath();
            if (rect.Width <= 0 || rect.Height <= 0)
            {
                path.AddRectangle(rect);
                return path;
            }
            int d = Math.Min(radius * 2, Math.Min(rect.Width, rect.Height));
            if (d <= 1)
            {
                path.AddRectangle(rect);
                return path;
            }
            path.AddArc(rect.X, rect.Y, d, d, 180, 90);
            path.AddArc(rect.Right - d, rect.Y, d, d, 270, 90);
            path.AddArc(rect.Right - d, rect.Bottom - d, d, d, 0, 90);
            path.AddArc(rect.X, rect.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }
    }

    enum ButtonTone
    {
        Secondary,
        Primary,
        Ghost,
        Running,
        Danger
    }

    enum ButtonGlyph
    {
        None,
        Play,
        Save,
        Reset,
        Folder,
        Stop,
        Log
    }

    sealed class DoubleBufferedPanel : Panel
    {
        public DoubleBufferedPanel()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw, true);
            UpdateStyles();
        }
    }

    sealed class DarkScrollPanel : Panel
    {
        sealed class SlimScrollBar : Control
        {
            readonly DarkScrollPanel owner;
            int scrollY;
            int viewportHeight;
            int contentHeight;
            bool dragging;
            bool hoverThumb;
            int dragStartY;
            int dragStartScroll;

            public SlimScrollBar(DarkScrollPanel parent)
            {
                owner = parent;
                DoubleBuffered = true;
                SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
                TabStop = false;
                BackColor = Theme.BgSidebar;
                UpdateStyles();
            }

            public void UpdateMetrics(int nextScrollY, int nextViewportHeight, int nextContentHeight)
            {
                scrollY = nextScrollY;
                viewportHeight = nextViewportHeight;
                contentHeight = nextContentHeight;
                Invalidate();
            }

            Rectangle GetThumbRect()
            {
                int trackH = Math.Max(1, Height - 6);
                int maxScroll = Math.Max(0, contentHeight - viewportHeight);
                int thumbH = Math.Min(trackH, Math.Max(24, (int)Math.Round(trackH * (viewportHeight / (double)Math.Max(1, contentHeight)))));
                int thumbY = 3 + (maxScroll > 0 ? (int)Math.Round((trackH - thumbH) * (scrollY / (double)maxScroll)) : 0);
                int thumbW = Math.Max(6, Width - 5);
                int thumbX = Math.Max(1, (Width - thumbW) / 2);
                return new Rectangle(thumbX, thumbY, thumbW, thumbH);
            }

            protected override void OnMouseDown(MouseEventArgs e)
            {
                base.OnMouseDown(e);
                if (e.Button != MouseButtons.Left) return;
                int maxScroll = Math.Max(0, contentHeight - viewportHeight);
                if (maxScroll <= 0) return;

                Rectangle thumb = GetThumbRect();
                if (e.Y >= thumb.Top && e.Y <= thumb.Bottom)
                {
                    dragging = true;
                    dragStartY = e.Y;
                    dragStartScroll = scrollY;
                    Invalidate();
                }
                else
                {
                    int page = Math.Max(48, viewportHeight - 48);
                    owner.ScrollY = scrollY + (e.Y < thumb.Top ? -page : page);
                }
            }

            protected override void OnMouseMove(MouseEventArgs e)
            {
                base.OnMouseMove(e);
                if (dragging)
                {
                    int maxScroll = Math.Max(0, contentHeight - viewportHeight);
                    int trackH = Math.Max(1, Height - 6);
                    int thumbH = GetThumbRect().Height;
                    int movable = Math.Max(1, trackH - thumbH);
                    int dy = e.Y - dragStartY;
                    owner.ScrollY = dragStartScroll + (int)Math.Round(dy * (maxScroll / (double)movable));
                    return;
                }

                bool nextHover = GetThumbRect().Contains(e.Location);
                if (nextHover != hoverThumb)
                {
                    hoverThumb = nextHover;
                    Invalidate();
                }
            }

            protected override void OnMouseUp(MouseEventArgs e)
            {
                base.OnMouseUp(e);
                if (dragging)
                {
                    dragging = false;
                    Invalidate();
                }
            }

            protected override void OnMouseLeave(EventArgs e)
            {
                base.OnMouseLeave(e);
                if (hoverThumb)
                {
                    hoverThumb = false;
                    Invalidate();
                }
            }

            protected override void OnPaint(PaintEventArgs e)
            {
                Graphics g = e.Graphics;
                g.FillRectangle(Theme.Brush(Theme.BgSidebar), ClientRectangle);
                if (contentHeight <= viewportHeight) return;

                Rectangle thumb = GetThumbRect();
                g.SmoothingMode = SmoothingMode.AntiAlias;
                Color thumbColor = dragging ? Theme.Accent : (hoverThumb ? Theme.InkMuted : Theme.BorderControl);
                using (GraphicsPath tp = Theme.CreateRoundRect(thumb, Math.Max(3, thumb.Width / 2)))
                    g.FillPath(Theme.Brush(thumbColor), tp);
            }
        }

        readonly int designWidth;
        readonly DoubleBufferedPanel contentHost;
        readonly SlimScrollBar scrollBar;
        int contentHeight;
        int scrollY;

        public Panel ContentHost { get { return contentHost; } }

        // 过滤时重建待显示列表。进入视口附近后保留控件，避免来回滚动反复创建窗口句柄。
        readonly List<Control> pendingRows = new List<Control>();

        public void BeginRows()
        {
            if (Visible) DarkPopupList.CloseIfOpen();
            pendingRows.Clear();
        }

        public void IncludeRow(Control row)
        {
            bool show = row.IsHandleCreated || NearViewport(row);
            row.Visible = show;
            if (!show) pendingRows.Add(row);
        }

        bool NearViewport(Control row)
        {
            int margin = Math.Max(90, ClientSize.Height / 4);
            return row.Bottom >= scrollY - margin && row.Top <= scrollY + ClientSize.Height + margin;
        }

        void RevealRows()
        {
            for (int i = pendingRows.Count - 1; i >= 0; i--)
            {
                Control row = pendingRows[i];
                if (!NearViewport(row)) continue;
                pendingRows.RemoveAt(i);
                row.Visible = true;
            }
        }

        public void BringRowIntoView(Control row)
        {
            int y = row.Top;
            for (Control p = row.Parent; p != null && p != contentHost; p = p.Parent) y += p.Top;
            if (y < scrollY) SetScrollY(y);
            else if (y + row.Height > scrollY + ClientSize.Height)
                SetScrollY(y + row.Height - ClientSize.Height);
        }
        public int MaxScrollY { get { return Math.Max(0, contentHeight - ClientSize.Height); } }

        public int ContentHeight
        {
            get { return contentHeight; }
            set
            {
                int next = Math.Max(0, value);
                if (contentHeight == next && scrollBar.Visible == (next > ClientSize.Height))
                {
                    UpdateScrollLayout();
                    return;
                }
                contentHeight = next;
                UpdateScrollLayout();
            }
        }

        public int ScrollY
        {
            get { return scrollY; }
            set { SetScrollY(value); }
        }

        public DarkScrollPanel(int baseDesignWidth = 886)
        {
            designWidth = Math.Max(100, baseDesignWidth);
            AutoScroll = false;
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw, true);
            UpdateStyles();

            contentHost = new DoubleBufferedPanel
            {
                AutoScroll = false,
                TabStop = false,
                BackColor = Theme.BgCanvas
            };
            scrollBar = new SlimScrollBar(this)
            {
                Visible = false
            };

            Controls.Add(contentHost);
            Controls.Add(scrollBar);
        }

        float ScaleFactor()
        {
            return Width > 0 ? Math.Max(0.8f, Width / (float)designWidth) : 1f;
        }

        public void ScrollToTop()
        {
            SetScrollY(0);
        }

        public void HandleMouseWheel(int delta)
        {
            if (MaxScrollY <= 0 || delta == 0) return;
            double step = Math.Max(64.0, 92.0 * ScaleFactor());
            int dy = (int)Math.Round((-delta / 120.0) * step);
            if (dy == 0) dy = delta > 0 ? -1 : 1;
            SetScrollY(scrollY + dy);
        }

        void SetScrollY(int next)
        {
            int clamped = Math.Max(0, Math.Min(MaxScrollY, next));
            if (clamped == scrollY) return;
            scrollY = clamped;
            RevealRows();
            contentHost.Top = -scrollY;
            DarkPopupList.FollowAnchor();
            scrollBar.UpdateMetrics(scrollY, ClientSize.Height, contentHeight);
        }

        void UpdateScrollLayout()
        {
            int w = ClientSize.Width;
            int h = ClientSize.Height;
            if (w <= 0 || h <= 0) return;

            int sw = Math.Max(10, (int)Math.Round(12 * ScaleFactor()));
            int barW = sw + 3;
            int maxS = Math.Max(0, contentHeight - h);
            bool hasScroll = maxS > 0;

            if (scrollY > maxS) scrollY = maxS;
            if (scrollY < 0) scrollY = 0;

            int hostW = hasScroll ? Math.Max(1, w - barW) : w;
            int hostH = Math.Max(h, contentHeight);
            contentHost.SetBounds(0, -scrollY, hostW, hostH);
            RevealRows();
            DarkPopupList.FollowAnchor();

            scrollBar.Visible = hasScroll;
            if (hasScroll)
            {
                scrollBar.SetBounds(w - barW, 0, barW, h);
                scrollBar.BringToFront();
                scrollBar.UpdateMetrics(scrollY, h, contentHeight);
            }
        }

        protected override void OnBackColorChanged(EventArgs e)
        {
            base.OnBackColorChanged(e);
            if (contentHost != null) contentHost.BackColor = BackColor;
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            UpdateScrollLayout();
        }

        protected override void ScaleControl(SizeF factor, BoundsSpecified specified)
        {
            base.ScaleControl(factor, specified);
            if (factor.Height != 1f && contentHeight > 0)
                contentHeight = (int)Math.Round(contentHeight * factor.Height);
            if (contentHost != null && scrollBar != null)
                UpdateScrollLayout();
        }

        protected override void OnMouseWheel(MouseEventArgs e)
        {
            base.OnMouseWheel(e);
            HandleMouseWheel(e.Delta);
        }
    }

    sealed class CardPanel : Panel
    {
        public int CornerRadius = 10;
        public Color FillColor = Theme.BgSurface;
        public Color? GradientBottomColor;
        public Color BorderColor = Theme.BorderSubtle;
        public Color OuterBackColor = Theme.BgCanvas;
        public bool ShowTopHighlight = true;

        public CardPanel()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw, true);
            UpdateStyles();
        }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            using (var bg = new SolidBrush(OuterBackColor))
                e.Graphics.FillRectangle(bg, ClientRectangle);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            float dpi = g.DpiX / 96f;
            int radius = Math.Max(4, (int)Math.Round(CornerRadius * dpi));
            var rect = new Rectangle(0, 0, Width - 1, Height - 1);
            if (rect.Width <= 1 || rect.Height <= 1) return;
            using (GraphicsPath path = Theme.CreateRoundRect(rect, radius))
            {
                if (GradientBottomColor.HasValue)
                {
                    using (var grad = new LinearGradientBrush(rect, FillColor, GradientBottomColor.Value, LinearGradientMode.Vertical))
                        g.FillPath(grad, path);
                }
                else
                {
                    using (var fill = new SolidBrush(FillColor))
                        g.FillPath(fill, path);
                }

                if (ShowTopHighlight && Width > radius * 2 + 8)
                {
                    using (var hiPen = new Pen(Color.FromArgb(20, 255, 255, 255), 1f))
                        g.DrawLine(hiPen, radius, 1, Width - radius - 1, 1);
                }

                using (var pen = new Pen(BorderColor, 1f))
                    g.DrawPath(pen, path);
            }
        }
    }

    sealed class PillBadge : Control
    {
        public Color PillBackColor = Theme.BgSurfaceAlt;
        public Color PillForeColor = Theme.InkSecondary;
        public Color PillBorderColor = Color.Transparent;

        public PillBadge()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            TabStop = false;
            UpdateStyles();
        }

        protected override void OnTextChanged(EventArgs e)
        {
            base.OnTextChanged(e);
            Invalidate();
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            var rect = new Rectangle(0, 0, Width - 1, Height - 1);
            int radius = Math.Max(4, Height / 2);
            using (GraphicsPath path = Theme.CreateRoundRect(rect, radius))
            using (var fill = new SolidBrush(PillBackColor))
            {
                g.FillPath(fill, path);
                if (PillBorderColor.A > 0 && PillBorderColor != Color.Transparent)
                {
                    using (var pen = new Pen(PillBorderColor, 1f))
                        g.DrawPath(pen, path);
                }
            }

            TextRenderer.DrawText(g, Text ?? "", Font, ClientRectangle, PillForeColor,
                TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
        }
    }

    sealed class DarkButton : Button
    {
        public ButtonTone Tone = ButtonTone.Secondary;
        public ButtonGlyph Glyph = ButtonGlyph.None;
        public bool AlignLeft = false;
        public int CornerRadius = 8;
        public string HoverText;

        bool hovered;
        bool pressed;

        public DarkButton()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            FlatStyle = FlatStyle.Flat;
            FlatAppearance.BorderSize = 0;
            UseVisualStyleBackColor = false;
            Cursor = Cursors.Hand;
            UpdateStyles();
        }

        protected override bool ShowFocusCues { get { return false; } }

        protected override void OnMouseEnter(EventArgs e)
        {
            hovered = true;
            Invalidate();
            base.OnMouseEnter(e);
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            hovered = false;
            pressed = false;
            Invalidate();
            base.OnMouseLeave(e);
        }

        protected override void OnMouseDown(MouseEventArgs mevent)
        {
            if (mevent.Button == MouseButtons.Left)
            {
                pressed = true;
                Invalidate();
            }
            base.OnMouseDown(mevent);
        }

        protected override void OnMouseUp(MouseEventArgs mevent)
        {
            pressed = false;
            Invalidate();
            base.OnMouseUp(mevent);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            float dpi = g.DpiX / 96f;
            int radius = Math.Max(4, (int)Math.Round(CornerRadius * dpi));

            Color fillLeft;
            Color fillRight;
            Color borderColor;
            Color inkColor;

            if (!Enabled)
            {
                fillLeft = fillRight = Theme.BgField;
                borderColor = Theme.BorderSubtle;
                inkColor = Theme.InkMuted;
            }
            else if (Tone == ButtonTone.Primary)
            {
                fillLeft = pressed ? Theme.AccentPress : (hovered ? Theme.AccentHover : Theme.Accent);
                fillRight = pressed ? Theme.AccentPress : (hovered ? Theme.Accent : Theme.AccentCyan);
                borderColor = Theme.Accent;
                inkColor = Theme.AccentInk;
            }
            else if (Tone == ButtonTone.Running)
            {
                if (pressed)
                {
                    fillLeft = fillRight = Theme.DangerPress;
                    borderColor = Theme.Danger;
                    inkColor = Color.White;
                }
                else if (hovered)
                {
                    fillLeft = Theme.Danger;
                    fillRight = Theme.DangerHover;
                    borderColor = Theme.DangerHover;
                    inkColor = Color.White;
                }
                else
                {
                    fillLeft = fillRight = Theme.AccentSoft;
                    borderColor = Theme.Accent;
                    inkColor = Theme.Accent;
                }
            }
            else if (Tone == ButtonTone.Danger)
            {
                fillLeft = fillRight = pressed ? Theme.DangerPress : (hovered ? Theme.DangerHover : Theme.Danger);
                borderColor = Theme.Danger;
                inkColor = Color.White;
            }
            else if (Tone == ButtonTone.Ghost)
            {
                fillLeft = fillRight = pressed ? Theme.BgField : (hovered ? Theme.BgSurfaceAlt : Color.Transparent);
                borderColor = (hovered || pressed) ? Theme.BorderSubtle : Color.Transparent;
                inkColor = (hovered || pressed) ? Theme.InkPrimary : Theme.InkSecondary;
            }
            else
            {
                fillLeft = fillRight = pressed ? Theme.BgField : (hovered ? Theme.BgFieldHover : Theme.BgSurfaceAlt);
                borderColor = hovered ? Theme.BorderControl : Theme.BorderSubtle;
                inkColor = Theme.InkPrimary;
            }

            var rect = new Rectangle(0, 0, Width - 1, Height - 1);
            if (rect.Width > 1 && rect.Height > 1)
            {
                using (GraphicsPath path = Theme.CreateRoundRect(rect, radius))
                {
                    if (fillLeft != fillRight)
                    {
                        using (var grad = new LinearGradientBrush(rect, fillLeft, fillRight, LinearGradientMode.Horizontal))
                            g.FillPath(grad, path);
                    }
                    else if (fillLeft.A > 0)
                    {
                        using (var fill = new SolidBrush(fillLeft))
                            g.FillPath(fill, path);
                    }
                    if (borderColor.A > 0 && borderColor != Color.Transparent)
                    {
                        using (var pen = new Pen(borderColor, Tone == ButtonTone.Running ? 1.2f : 1f))
                            g.DrawPath(pen, path);
                    }
                }
            }

            string shownText = (Enabled && hovered && !string.IsNullOrEmpty(HoverText)) ? HoverText : (Text ?? "");
            bool hasText = shownText.Length > 0;
            int glyphSize = Glyph == ButtonGlyph.None ? 0 : Math.Max(12, (int)Math.Round(13 * dpi));
            int gap = (Glyph == ButtonGlyph.None || !hasText) ? 0 : Math.Max(6, (int)Math.Round(7 * dpi));
            Size textSize = hasText
                ? TextRenderer.MeasureText(g, shownText, Font, new Size(Width, Height), TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix)
                : Size.Empty;
            int totalW = glyphSize + gap + textSize.Width;

            int startX = AlignLeft
                ? Math.Max(10, (int)Math.Round(11 * dpi))
                : Math.Max(2, (Width - totalW) / 2);

            if (Glyph != ButtonGlyph.None)
            {
                int gy = (Height - glyphSize) / 2;
                DrawGlyph(g, Glyph, new Rectangle(startX, gy, glyphSize, glyphSize), inkColor, dpi);
            }

            if (hasText)
            {
                int textX = startX + (Glyph == ButtonGlyph.None ? 0 : glyphSize + gap);
                int padRight = AlignLeft ? 6 : 2;
                var textRect = new Rectangle(textX, 0, Math.Max(1, Width - textX - padRight), Height);
                TextRenderer.DrawText(g, shownText, Font, textRect, inkColor,
                    TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
            }
        }

        static void DrawGlyph(Graphics g, ButtonGlyph glyph, Rectangle r, Color color, float dpi)
        {
            float stroke = Math.Max(1.3f, 1.4f * dpi);
            using (var pen = new Pen(color, stroke) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
            using (var brush = new SolidBrush(color))
            {
                if (glyph == ButtonGlyph.Play)
                {
                    var pts = new[]
                    {
                        new PointF(r.Left + r.Width * 0.24f, r.Top + r.Height * 0.14f),
                        new PointF(r.Left + r.Width * 0.86f, r.Top + r.Height * 0.50f),
                        new PointF(r.Left + r.Width * 0.24f, r.Top + r.Height * 0.86f)
                    };
                    g.FillPolygon(brush, pts);
                }
                else if (glyph == ButtonGlyph.Stop)
                {
                    var box = new Rectangle((int)Math.Round(r.Left + r.Width * 0.18f), (int)Math.Round(r.Top + r.Height * 0.18f),
                        Math.Max(6, (int)Math.Round(r.Width * 0.64f)), Math.Max(6, (int)Math.Round(r.Height * 0.64f)));
                    using (GraphicsPath sq = Theme.CreateRoundRect(box, 2))
                        g.FillPath(brush, sq);
                }
                else if (glyph == ButtonGlyph.Save)
                {
                    g.DrawRectangle(pen, r.Left + 1.5f, r.Top + 1.5f, r.Width - 3f, r.Height - 3f);
                    g.DrawLine(pen, r.Left + r.Width * 0.28f, r.Top + 1.5f, r.Left + r.Width * 0.28f, r.Top + r.Height * 0.44f);
                    g.DrawLine(pen, r.Left + r.Width * 0.72f, r.Top + 1.5f, r.Left + r.Width * 0.72f, r.Top + r.Height * 0.44f);
                    g.DrawLine(pen, r.Left + r.Width * 0.28f, r.Top + r.Height * 0.44f, r.Left + r.Width * 0.72f, r.Top + r.Height * 0.44f);
                }
                else if (glyph == ButtonGlyph.Reset)
                {
                    var arcRect = new RectangleF(r.Left + 1.5f, r.Top + 1.5f, r.Width - 3f, r.Height - 3f);
                    g.DrawArc(pen, arcRect, 35, 275);
                    g.DrawLine(pen, r.Left + r.Width * 0.14f, r.Top + r.Height * 0.24f, r.Left + r.Width * 0.42f, r.Top + r.Height * 0.24f);
                    g.DrawLine(pen, r.Left + r.Width * 0.14f, r.Top + r.Height * 0.24f, r.Left + r.Width * 0.14f, r.Top + r.Height * 0.52f);
                }
                else if (glyph == ButtonGlyph.Folder)
                {
                    var pts = new[]
                    {
                        new PointF(r.Left + 1f, r.Top + r.Height * 0.22f),
                        new PointF(r.Left + r.Width * 0.40f, r.Top + r.Height * 0.22f),
                        new PointF(r.Left + r.Width * 0.52f, r.Top + r.Height * 0.36f),
                        new PointF(r.Right - 1f, r.Top + r.Height * 0.36f),
                        new PointF(r.Right - 1f, r.Bottom - 1.5f),
                        new PointF(r.Left + 1f, r.Bottom - 1.5f)
                    };
                    g.DrawPolygon(pen, pts);
                }
                else if (glyph == ButtonGlyph.Log)
                {
                    g.DrawRectangle(pen, r.Left + 2f, r.Top + 1.2f, r.Width - 4f, r.Height - 2.4f);
                    g.DrawLine(pen, r.Left + r.Width * 0.30f, r.Top + r.Height * 0.36f, r.Left + r.Width * 0.70f, r.Top + r.Height * 0.36f);
                    g.DrawLine(pen, r.Left + r.Width * 0.30f, r.Top + r.Height * 0.56f, r.Left + r.Width * 0.70f, r.Top + r.Height * 0.56f);
                    g.DrawLine(pen, r.Left + r.Width * 0.30f, r.Top + r.Height * 0.74f, r.Left + r.Width * 0.56f, r.Top + r.Height * 0.74f);
                }
            }
        }
    }

    sealed class NavItemButton : Control
    {
        public int IconKind;
        public string BadgeText = "";
        public bool BadgeAccent;

        bool selected;
        bool hovered;

        public bool Selected
        {
            get { return selected; }
            set
            {
                if (selected == value) return;
                selected = value;
                Invalidate();
            }
        }

        public NavItemButton()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            Cursor = Cursors.Hand;
            TabStop = true;
            UpdateStyles();
        }

        public void SetBadge(string text, bool accent)
        {
            if (BadgeText == (text ?? "") && BadgeAccent == accent) return;
            BadgeText = text ?? "";
            BadgeAccent = accent;
            Invalidate();
        }

        protected override void OnMouseEnter(EventArgs e)
        {
            hovered = true;
            Invalidate();
            base.OnMouseEnter(e);
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            hovered = false;
            Invalidate();
            base.OnMouseLeave(e);
        }

        protected override bool IsInputKey(Keys keyData)
        {
            return keyData == Keys.Enter || keyData == Keys.Space || base.IsInputKey(keyData);
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Enter || e.KeyCode == Keys.Space)
            {
                OnClick(EventArgs.Empty);
                e.Handled = true;
            }
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            using (var clear = new SolidBrush(Theme.BgSidebar))
                g.FillRectangle(clear, ClientRectangle);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            float dpi = g.DpiX / 96f;
            int radius = Math.Max(5, (int)Math.Round(8 * dpi));

            if (selected || hovered)
            {
                Color bg = selected ? Theme.BgSurfaceAlt : Color.FromArgb(20, 26, 36);
                var rect = new Rectangle(0, 0, Width - 1, Height - 1);
                using (GraphicsPath path = Theme.CreateRoundRect(rect, radius))
                using (var fill = new SolidBrush(bg))
                {
                    g.FillPath(fill, path);
                    if (selected)
                    {
                        using (var border = new Pen(Theme.BorderSubtle, 1f))
                            g.DrawPath(border, path);
                    }
                }
            }

            if (selected)
            {
                int barW = Math.Max(3, (int)Math.Round(3.5f * dpi));
                int barH = Math.Max(14, Height - (int)Math.Round(16 * dpi));
                int barY = (Height - barH) / 2;
                var barRect = new Rectangle(Math.Max(2, (int)Math.Round(2 * dpi)), barY, barW, barH);
                using (GraphicsPath bar = Theme.CreateRoundRect(barRect, 2))
                using (var accentBrush = new LinearGradientBrush(barRect, Theme.Accent, Theme.AccentCyan, LinearGradientMode.Vertical))
                    g.FillPath(accentBrush, bar);
            }

            int iconSize = Math.Max(14, (int)Math.Round(15 * dpi));
            int iconX = (int)Math.Round(14 * dpi);
            int iconY = (Height - iconSize) / 2;
            Color iconColor = selected ? Theme.Accent : (hovered ? Theme.InkPrimary : Theme.InkSecondary);
            DrawNavIcon(g, IconKind, new Rectangle(iconX, iconY, iconSize, iconSize), iconColor, dpi);

            int badgeSpace = 0;
            if (!string.IsNullOrEmpty(BadgeText) && Width >= 210 * dpi)
            {
                Font badgeFont = Theme.CachedFont(Font.FontFamily, 7.8f, FontStyle.Bold);
                Size measured = TextRenderer.MeasureText(g, BadgeText, badgeFont, new Size(Width, Height), TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);
                int bw = Math.Max((int)Math.Round(26 * dpi), measured.Width + (int)Math.Round(12 * dpi));
                int bh = Math.Max(18, (int)Math.Round(20 * dpi));
                int bx = Width - bw - (int)Math.Round(10 * dpi);
                int by = (Height - bh) / 2;
                var brect = new Rectangle(bx, by, bw, bh);
                Color bFill = BadgeAccent ? Theme.AccentSoft : Theme.BgField;
                Color bBorder = BadgeAccent ? Theme.AccentBorder : Theme.BorderSubtle;
                Color bText = BadgeAccent ? Theme.Accent : Theme.InkSecondary;
                using (GraphicsPath bpath = Theme.CreateRoundRect(brect, bh / 2))
                using (var pen = new Pen(bBorder, 1f))
                {
                    g.FillPath(Theme.Brush(bFill), bpath);
                    g.DrawPath(pen, bpath);
                }
                TextRenderer.DrawText(g, BadgeText, badgeFont, brect, bText,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);
                badgeSpace = bw + (int)Math.Round(14 * dpi);
            }

            int textX = iconX + iconSize + (int)Math.Round(10 * dpi);
            var textRect = new Rectangle(textX, 0, Math.Max(1, Width - textX - badgeSpace - 4), Height);
            Color textColor = selected ? Theme.InkPrimary : (hovered ? Theme.InkPrimary : Theme.InkSecondary);
            TextRenderer.DrawText(g, Text ?? "", Font, textRect, textColor,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
        }

        static void DrawNavIcon(Graphics g, int kind, Rectangle r, Color color, float dpi)
        {
            float stroke = Math.Max(1.4f, 1.5f * dpi);
            using (var pen = new Pen(color, stroke) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
            using (var brush = new SolidBrush(color))
            {
                if (kind == 0)
                {
                    var pts = new[]
                    {
                        new PointF(r.Left + r.Width * 0.24f, r.Top + r.Height * 0.14f),
                        new PointF(r.Left + r.Width * 0.86f, r.Top + r.Height * 0.50f),
                        new PointF(r.Left + r.Width * 0.24f, r.Top + r.Height * 0.86f)
                    };
                    g.DrawPolygon(pen, pts);
                }
                else if (kind == 1)
                {
                    g.DrawRectangle(pen, r.Left + 1f, r.Top + r.Height * 0.12f, r.Width - 2f, r.Height * 0.60f);
                    g.DrawLine(pen, r.Left + r.Width * 0.50f, r.Top + r.Height * 0.72f, r.Left + r.Width * 0.50f, r.Top + r.Height * 0.90f);
                    g.DrawLine(pen, r.Left + r.Width * 0.26f, r.Top + r.Height * 0.90f, r.Left + r.Width * 0.74f, r.Top + r.Height * 0.90f);
                }
                else if (kind == 2)
                {
                    var body = new RectangleF(r.Left + 0.5f, r.Top + r.Height * 0.22f, r.Width - 1f, r.Height * 0.58f);
                    using (GraphicsPath gp = Theme.CreateRoundRect(Rectangle.Round(body), 4))
                        g.DrawPath(pen, gp);
                    g.DrawLine(pen, r.Left + r.Width * 0.28f, r.Top + r.Height * 0.38f, r.Left + r.Width * 0.28f, r.Top + r.Height * 0.64f);
                    g.DrawLine(pen, r.Left + r.Width * 0.16f, r.Top + r.Height * 0.51f, r.Left + r.Width * 0.40f, r.Top + r.Height * 0.51f);
                    g.FillEllipse(brush, r.Left + r.Width * 0.68f, r.Top + r.Height * 0.39f, r.Width * 0.15f, r.Width * 0.15f);
                    g.FillEllipse(brush, r.Left + r.Width * 0.58f, r.Top + r.Height * 0.53f, r.Width * 0.15f, r.Width * 0.15f);
                }
                else
                {
                    float[] ys = { 0.22f, 0.50f, 0.78f };
                    float[] ks = { 0.34f, 0.70f, 0.44f };
                    for (int i = 0; i < 3; i++)
                    {
                        float y = r.Top + r.Height * ys[i];
                        float kx = r.Left + r.Width * ks[i];
                        g.DrawLine(pen, r.Left + 1f, y, r.Right - 1f, y);
                        g.FillEllipse(brush, kx - 2.2f * dpi, y - 2.2f * dpi, 4.4f * dpi, 4.4f * dpi);
                    }
                }
            }
        }
    }

    sealed class DarkPopupList : Control
    {
        const int MaxVisibleRows = 10;

        sealed class PopupDropDown : ToolStripDropDown
        {
            readonly DarkPopupList content;

            public PopupDropDown(DarkPopupList listContent)
            {
                content = listContent;
                AutoSize = false;
                Padding = Padding.Empty;
                Margin = Padding.Empty;
                DropShadowEnabled = true;
                AutoClose = true;
                BackColor = Theme.BgField;
            }

            protected override bool ProcessDialogKey(Keys keyData)
            {
                if (content != null && content.HandleNavigationKey(keyData & Keys.KeyCode))
                    return true;
                return base.ProcessDialogKey(keyData);
            }

            protected override void OnMouseWheel(MouseEventArgs e)
            {
                base.OnMouseWheel(e);
                if (content != null) content.HandleWheel(e.Delta);
            }
        }

        static DarkPopupList shared;
        static PopupDropDown sharedDropDown;
        static ToolStripControlHost sharedHost;
        Rectangle anchorInOwner;
        static Control lastClosedOwner;
        static int lastClosedTick;

        Control ownerControl;
        readonly List<object> items = new List<object>();
        int selectedIndex = -1;
        int hoverIndex = -1;
        int scrollTop;
        int rowHeight = 28;
        int visibleRows = 1;
        Action<int> onPick;
        bool draggingScroll;
        int dragStartY;
        int dragStartTop;

        DarkPopupList()
        {
            DoubleBuffered = true;
            BackColor = Theme.BgField;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            UpdateStyles();
        }

        static void EnsureShared()
        {
            if (shared != null && !shared.IsDisposed && sharedDropDown != null && !sharedDropDown.IsDisposed) return;
            shared = new DarkPopupList();
            sharedHost = new ToolStripControlHost(shared)
            {
                AutoSize = false,
                Padding = Padding.Empty,
                Margin = Padding.Empty
            };
            sharedDropDown = new PopupDropDown(shared);
            sharedDropDown.Items.Add(sharedHost);
            sharedDropDown.Closed += delegate(object sender, ToolStripDropDownClosedEventArgs e)
            {
                if (shared != null && !shared.IsDisposed) shared.OnDropDownClosed(e.CloseReason);
            };
        }

        public static bool WasJustClosedFor(Control control)
        {
            return control != null
                && ReferenceEquals(lastClosedOwner, control)
                && unchecked(Environment.TickCount - lastClosedTick) < 220;
        }

        public static bool IsAnyOpen
        {
            get { return sharedDropDown != null && !sharedDropDown.IsDisposed && sharedDropDown.Visible; }
        }

        public static bool IsOpenFor(Control control)
        {
            return shared != null && !shared.IsDisposed
                && sharedDropDown != null && !sharedDropDown.IsDisposed && sharedDropDown.Visible
                && ReferenceEquals(shared.ownerControl, control);
        }

        public static void CloseIfOpen()
        {
            if (sharedDropDown != null && !sharedDropDown.IsDisposed && sharedDropDown.Visible)
                sharedDropDown.Close(ToolStripDropDownCloseReason.CloseCalled);
        }

        public static void ShowFor(Control owner, Rectangle screenAnchor, IList<object> sourceItems, int selectedIdx, Font font, Action<int> onPicked)
        {
            if (owner == null || sourceItems == null || sourceItems.Count == 0) return;
            EnsureShared();
            shared.Open(owner, screenAnchor, sourceItems, selectedIdx, font, onPicked);
        }

        void Open(Control owner, Rectangle screenAnchor, IList<object> sourceItems, int selectedIdx, Font font, Action<int> onPicked)
        {
            if (sharedDropDown.Visible)
                sharedDropDown.Close(ToolStripDropDownCloseReason.CloseCalled);

            ownerControl = owner;
            anchorInOwner = owner.RectangleToClient(screenAnchor);
            onPick = onPicked;
            items.Clear();
            for (int i = 0; i < sourceItems.Count; i++) items.Add(sourceItems[i]);
            selectedIndex = (selectedIdx >= 0 && selectedIdx < items.Count) ? selectedIdx : -1;
            hoverIndex = selectedIndex;
            draggingScroll = false;

            if (font != null) Font = font;
            rowHeight = Math.Max(26, (Font != null ? Font.Height : 16) + 10);
            visibleRows = Math.Max(1, Math.Min(items.Count, MaxVisibleRows));

            int popupW = Math.Max(screenAnchor.Width, 120);
            Rectangle work = Screen.FromRectangle(screenAnchor).WorkingArea;
            int available = Math.Max(work.Bottom - screenAnchor.Bottom, screenAnchor.Top - work.Top);
            visibleRows = Math.Max(1, Math.Min(visibleRows, (available - 4) / rowHeight));
            int popupH = visibleRows * rowHeight + 2;
            scrollTop = Math.Max(0, Math.Min(items.Count - visibleRows, selectedIndex - visibleRows / 2));

            var sz = new Size(popupW, popupH);
            Size = sz;
            sharedHost.Size = sz;
            sharedDropDown.Size = sz;
            sharedDropDown.Show(PopupOrigin(screenAnchor, sz));
            Invalidate();
            owner.Invalidate();
        }

        static Point PopupOrigin(Rectangle anchor, Size size)
        {
            Rectangle work = Screen.FromRectangle(anchor).WorkingArea;
            int x = Math.Max(work.Left, Math.Min(anchor.Left, work.Right - size.Width));
            int y = anchor.Bottom + 2;
            if (y + size.Height > work.Bottom) y = anchor.Top - size.Height - 2;
            return new Point(x, Math.Max(work.Top, y));
        }

        // ToolStripDropDown 是独立窗口。原生控件按当前屏幕位置跟随，虚拟行另计列表内偏移。
        public static void FollowAnchor(Control virtualList = null, int offset = 0)
        {
            if (!IsAnyOpen || shared == null || shared.ownerControl == null) return;
            Control owner = shared.ownerControl;
            if (virtualList != null && owner != virtualList) return;
            if (owner.IsDisposed || !owner.Visible || !owner.IsHandleCreated)
            {
                CloseIfOpen();
                return;
            }
            Rectangle local = shared.anchorInOwner;
            local.Offset(0, offset);
            shared.anchorInOwner = local;
            Rectangle anchor = owner.RectangleToScreen(shared.anchorInOwner);
            for (Control p = owner; p != null; p = p.Parent)
            {
                if (!p.RectangleToScreen(p.ClientRectangle).Contains(anchor))
                {
                    CloseIfOpen();
                    return;
                }
            }
            Point location = PopupOrigin(anchor, sharedDropDown.Size);
            if (location.Y + sharedDropDown.Height > anchor.Top && location.Y < anchor.Bottom)
                CloseIfOpen();
            else if (sharedDropDown.Location != location)
                sharedDropDown.Location = location;
        }

        public static bool WheelInside(Point pt, int delta)
        {
            if (!IsAnyOpen || !sharedDropDown.Bounds.Contains(pt)) return false;
            shared.HandleWheel(delta);
            return true;
        }

        void OnDropDownClosed(ToolStripDropDownCloseReason reason)
        {
            Control prevOwner = ownerControl;
            lastClosedOwner = reason == ToolStripDropDownCloseReason.AppClicked ? prevOwner : null;
            lastClosedTick = Environment.TickCount;
            ownerControl = null;
            onPick = null;
            draggingScroll = false;
            if (prevOwner != null && !prevOwner.IsDisposed) prevOwner.Invalidate();
        }

        bool HasScrollbar()
        {
            return items.Count > visibleRows;
        }

        Rectangle GetThumbRect()
        {
            int trackH = Math.Max(1, Height - 4);
            int thumbH = Math.Max(20, (int)Math.Round(trackH * (visibleRows / (double)items.Count)));
            int maxTop = Math.Max(1, items.Count - visibleRows);
            int thumbY = 2 + (int)Math.Round((trackH - thumbH) * (scrollTop / (double)maxTop));
            return new Rectangle(Width - 9, thumbY, 6, thumbH);
        }

        void SetHoverIndex(int next)
        {
            if (next == hoverIndex) return;
            int prev = hoverIndex;
            hoverIndex = next;
            InvalidateRow(prev);
            InvalidateRow(next);
        }

        void InvalidateRow(int index)
        {
            if (index < scrollTop || index >= scrollTop + visibleRows) return;
            int y = 1 + (index - scrollTop) * rowHeight;
            Invalidate(new Rectangle(1, y, Math.Max(1, Width - 2), rowHeight));
        }

        void ScrollBy(int deltaRows)
        {
            int maxTop = Math.Max(0, items.Count - visibleRows);
            int next = Math.Max(0, Math.Min(maxTop, scrollTop + deltaRows));
            if (next == scrollTop) return;
            scrollTop = next;
            Invalidate();
        }

        public void HandleWheel(int delta)
        {
            if (!HasScrollbar() || delta == 0) return;
            ScrollBy(delta > 0 ? -3 : 3);
            int y = PointToClient(MousePosition).Y - 1;
            if (y >= 0 && y < visibleRows * rowHeight) SetHoverIndex(scrollTop + y / rowHeight);
        }

        void CommitSelection(int idx)
        {
            Action<int> cb = onPick;
            onPick = null;
            if (sharedDropDown != null && !sharedDropDown.IsDisposed && sharedDropDown.Visible)
                sharedDropDown.Close(ToolStripDropDownCloseReason.ItemClicked);
            if (cb != null && idx >= 0 && idx < items.Count)
                cb(idx);
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            base.OnMouseMove(e);
            if (draggingScroll && HasScrollbar())
            {
                int trackH = Math.Max(1, Height - 4);
                int thumbH = GetThumbRect().Height;
                int movable = Math.Max(1, trackH - thumbH);
                int maxTop = Math.Max(1, items.Count - visibleRows);
                int dy = e.Y - dragStartY;
                int nextTop = Math.Max(0, Math.Min(maxTop, dragStartTop + (int)Math.Round(dy * (maxTop / (double)movable))));
                if (nextTop != scrollTop)
                {
                    scrollTop = nextTop;
                    Invalidate();
                }
                return;
            }

            if (HasScrollbar() && e.X >= Width - 12)
            {
                Cursor = Cursors.Default;
                return;
            }

            Cursor = Cursors.Hand;
            int rel = (e.Y - 1) / rowHeight;
            int idx = (rel >= 0 && rel < visibleRows) ? (scrollTop + rel) : -1;
            if (idx >= items.Count) idx = -1;
            SetHoverIndex(idx);
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            base.OnMouseDown(e);
            if (e.Button != MouseButtons.Left) return;

            if (HasScrollbar() && e.X >= Width - 12)
            {
                Rectangle thumb = GetThumbRect();
                if (e.Y >= thumb.Top && e.Y <= thumb.Bottom)
                {
                    draggingScroll = true;
                    dragStartY = e.Y;
                    dragStartTop = scrollTop;
                }
                else
                {
                    ScrollBy(e.Y < thumb.Top ? -visibleRows : visibleRows);
                }
                return;
            }

            int rel = (e.Y - 1) / rowHeight;
            int idx = (rel >= 0 && rel < visibleRows) ? (scrollTop + rel) : -1;
            if (idx >= 0 && idx < items.Count)
                CommitSelection(idx);
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            base.OnMouseUp(e);
            draggingScroll = false;
        }

        protected override void OnMouseWheel(MouseEventArgs e)
        {
            base.OnMouseWheel(e);
            HandleWheel(e.Delta);
        }

        public bool HandleNavigationKey(Keys key)
        {
            if (key == Keys.Escape)
            {
                CloseIfOpen();
                return true;
            }
            if (key == Keys.Enter || key == Keys.Space)
            {
                int pick = hoverIndex >= 0 ? hoverIndex : selectedIndex;
                if (pick >= 0 && pick < items.Count) CommitSelection(pick);
                else CloseIfOpen();
                return true;
            }
            if (key == Keys.Down || key == Keys.Up || key == Keys.Home || key == Keys.End || key == Keys.PageDown || key == Keys.PageUp)
            {
                int cur = hoverIndex >= 0 ? hoverIndex : Math.Max(0, selectedIndex);
                int next = cur;
                if (key == Keys.Down) next = Math.Min(items.Count - 1, cur + 1);
                else if (key == Keys.Up) next = Math.Max(0, cur - 1);
                else if (key == Keys.Home) next = 0;
                else if (key == Keys.End) next = items.Count - 1;
                else if (key == Keys.PageDown) next = Math.Min(items.Count - 1, cur + visibleRows);
                else if (key == Keys.PageUp) next = Math.Max(0, cur - visibleRows);

                hoverIndex = next;
                if (next < scrollTop) scrollTop = next;
                else if (next >= scrollTop + visibleRows) scrollTop = next - visibleRows + 1;
                Invalidate();
                return true;
            }
            return false;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.FillRectangle(Theme.Brush(Theme.BgField), ClientRectangle);

            bool hasScroll = HasScrollbar();
            int contentW = Width - 2 - (hasScroll ? 11 : 0);

            for (int r = 0; r < visibleRows; r++)
            {
                int idx = scrollTop + r;
                if (idx >= items.Count) break;
                int y = 1 + r * rowHeight;
                var rowRect = new Rectangle(1, y, contentW, rowHeight);
                bool isHover = idx == hoverIndex;
                bool isSel = idx == selectedIndex;

                if (isHover)
                    g.FillRectangle(Theme.Brush(Theme.BgSurfaceAlt), rowRect);
                else if (isSel)
                    g.FillRectangle(Theme.Brush(Theme.BgRowAlt), rowRect);

                if (isSel)
                    g.FillRectangle(Theme.Brush(Theme.Accent), new Rectangle(2, y + 5, 2, Math.Max(8, rowHeight - 10)));

                Color textColor = (isHover || isSel) ? Theme.Accent : Theme.InkPrimary;
                var textRect = new Rectangle(10, y, Math.Max(10, contentW - 14), rowHeight);
                string text = items[idx] != null ? items[idx].ToString() : "";
                TextRenderer.DrawText(g, text, Font, textRect, textColor,
                    TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
            }

            if (hasScroll)
            {
                g.FillRectangle(Theme.Brush(Theme.BgSidebar), new Rectangle(Width - 11, 1, 10, Height - 2));
                Rectangle thumb = GetThumbRect();
                g.SmoothingMode = SmoothingMode.AntiAlias;
                using (GraphicsPath tp = Theme.CreateRoundRect(thumb, 3))
                    g.FillPath(Theme.Brush(Theme.BorderControl), tp);
                g.SmoothingMode = SmoothingMode.Default;
            }

            using (var borderPen = new Pen(Theme.BorderControl, 1f))
                g.DrawRectangle(borderPen, 0, 0, Width - 1, Height - 1);
        }
    }

    sealed class DarkComboBox : Control
    {
        public sealed class ObjectList : List<object>
        {
            public void AddRange(object[] array)
            {
                if (array == null) return;
                for (int i = 0; i < array.Length; i++) Add(array[i]);
            }
        }

        public readonly ObjectList Items = new ObjectList();
        public event EventHandler SelectedIndexChanged;

        int selectedIndex = -1;
        bool highlightModified;
        bool hovered;

        public bool HighlightModified
        {
            get { return highlightModified; }
            set
            {
                if (highlightModified == value) return;
                highlightModified = value;
                Invalidate();
            }
        }

        public bool DroppedDown
        {
            get { return DarkPopupList.IsOpenFor(this); }
        }

        public int SelectedIndex
        {
            get { return selectedIndex; }
            set
            {
                int norm = (value >= 0 && value < Items.Count) ? value : -1;
                if (selectedIndex == norm) return;
                selectedIndex = norm;
                Invalidate();
                EventHandler handler = SelectedIndexChanged;
                if (handler != null) handler(this, EventArgs.Empty);
            }
        }

        public object SelectedItem
        {
            get { return (selectedIndex >= 0 && selectedIndex < Items.Count) ? Items[selectedIndex] : null; }
            set
            {
                if (value == null)
                {
                    SelectedIndex = -1;
                    return;
                }
                for (int i = 0; i < Items.Count; i++)
                {
                    if (object.Equals(Items[i], value))
                    {
                        SelectedIndex = i;
                        return;
                    }
                }
                SelectedIndex = -1;
            }
        }

        public override string Text
        {
            get
            {
                object item = SelectedItem;
                return item != null ? item.ToString() : "";
            }
            set
            {
                if (value == null) return;
                for (int i = 0; i < Items.Count; i++)
                {
                    if (Items[i] != null && string.Equals(Items[i].ToString(), value, StringComparison.OrdinalIgnoreCase))
                    {
                        SelectedIndex = i;
                        return;
                    }
                }
            }
        }

        public DarkComboBox()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint | ControlStyles.Selectable, true);
            Cursor = Cursors.Hand;
            TabStop = true;
            BackColor = Theme.BgField;
            ForeColor = Theme.InkPrimary;
            UpdateStyles();
        }

        public void OpenDropdown()
        {
            if (!Enabled || Items.Count == 0) return;
            Focus();
            Rectangle anchor = RectangleToScreen(ClientRectangle);
            DarkPopupList.ShowFor(this, anchor, Items, selectedIndex, Font, delegate(int picked)
            {
                SelectedIndex = picked;
            });
        }

        protected override void OnMouseEnter(EventArgs e)
        {
            hovered = true;
            Invalidate();
            base.OnMouseEnter(e);
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            hovered = false;
            Invalidate();
            base.OnMouseLeave(e);
        }

        protected override void OnGotFocus(EventArgs e)
        {
            base.OnGotFocus(e);
            Invalidate();
        }

        protected override void OnLostFocus(EventArgs e)
        {
            base.OnLostFocus(e);
            Invalidate();
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            base.OnMouseDown(e);
            if (e.Button != MouseButtons.Left || !Enabled) return;
            if (DarkPopupList.WasJustClosedFor(this)) return;
            OpenDropdown();
        }

        protected override bool IsInputKey(Keys keyData)
        {
            return keyData == Keys.Down || keyData == Keys.Enter || keyData == Keys.Space || base.IsInputKey(keyData);
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Space || e.KeyCode == Keys.Enter || e.KeyCode == Keys.Down || e.KeyCode == Keys.F4)
            {
                OpenDropdown();
                e.Handled = true;
                return;
            }
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            float dpi = g.DpiX / 96f;
            int w = ClientSize.Width;
            int h = ClientSize.Height;
            if (w <= 4 || h <= 4) return;

            bool open = DroppedDown;
            int btnW = Math.Max(22, (int)Math.Round(24 * dpi));
            int radius = Math.Max(4, (int)Math.Round(6 * dpi));
            Color borderColor = !Enabled
                ? Theme.BorderSubtle
                : (Focused || open ? Theme.BorderFocus : (highlightModified ? Theme.AccentBorder : (hovered ? Theme.InkMuted : Theme.BorderControl)));

            g.SmoothingMode = SmoothingMode.AntiAlias;
            var outerRect = new Rectangle(0, 0, w - 1, h - 1);
            using (GraphicsPath path = Theme.CreateRoundRect(outerRect, radius))
            {
                g.FillPath(Theme.Brush(Theme.BgField), path);

                GraphicsState savedClip = g.Save();
                g.SetClip(path, CombineMode.Intersect);
                var btnRect = new Rectangle(w - btnW - 1, 1, btnW + 1, h - 2);
                g.FillRectangle(Theme.Brush(hovered || open ? Theme.BgFieldHover : Theme.BgSurfaceAlt), btnRect);
                using (var sepPen = new Pen(Theme.BorderSubtle, 1f))
                    g.DrawLine(sepPen, btnRect.Left, 1, btnRect.Left, h - 2);
                g.Restore(savedClip);

                using (var borderPen = new Pen(borderColor, 1f))
                    g.DrawPath(borderPen, path);
            }

            float cx = (w - btnW - 1) + btnW * 0.5f;
            float cy = h * 0.5f;
            float dx = 3.8f * dpi;
            float dy = (open ? -2.0f : 2.0f) * dpi;
            Color arrowColor = !Enabled ? Theme.InkMuted : (open || highlightModified ? Theme.Accent : Theme.InkSecondary);
            using (var arrowPen = new Pen(arrowColor, Math.Max(1.4f, 1.5f * dpi)) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
            {
                g.DrawLines(arrowPen, new[]
                {
                    new PointF(cx - dx, cy - dy * 0.5f),
                    new PointF(cx, cy + dy),
                    new PointF(cx + dx, cy - dy * 0.5f)
                });
            }

            int padX = Math.Max(8, (int)Math.Round(9 * dpi));
            var textRect = new Rectangle(padX, 0, Math.Max(10, w - btnW - padX - 4), h);
            Color ink = !Enabled ? Theme.InkMuted : Theme.InkPrimary;
            TextRenderer.DrawText(g, Text, Font, textRect, ink,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
        }
    }

    sealed class CueTextBox : TextBox
    {
        const int WM_PAINT = 0x000F;
        const int WM_PRINT = 0x0317;
        const int WM_PRINTCLIENT = 0x0318;

        public string Placeholder = "";

        protected override void WndProc(ref Message m)
        {
            base.WndProc(ref m);
            if (m.Msg != WM_PAINT && m.Msg != WM_PRINT && m.Msg != WM_PRINTCLIENT) return;
            if (TextLength != 0 || Focused || string.IsNullOrEmpty(Placeholder)) return;

            if (m.Msg == WM_PAINT)
            {
                using (Graphics g = Graphics.FromHwnd(Handle))
                    DrawPlaceholder(g);
            }
            else if (m.WParam != IntPtr.Zero)
            {
                using (Graphics g = Graphics.FromHdc(m.WParam))
                    DrawPlaceholder(g);
            }
        }

        void DrawPlaceholder(Graphics g)
        {
            TextRenderer.DrawText(g, Placeholder, Font, ClientRectangle, Theme.InkMuted,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
        }
    }

    sealed class DarkTextBox : Panel
    {
        public readonly CueTextBox Inner = new CueTextBox();
        readonly string suffixText;

        public DarkTextBox(string accessibleName, string placeholderText, string suffix)
        {
            suffixText = suffix ?? "";

            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw, true);
            BackColor = Theme.BgField;
            TabStop = false;
            Padding = new Padding(0);

            Inner.Placeholder = placeholderText ?? "";
            Inner.BorderStyle = BorderStyle.None;
            Inner.BackColor = Theme.BgField;
            Inner.ForeColor = Theme.InkPrimary;
            Inner.AccessibleName = accessibleName;
            Inner.GotFocus += delegate { Invalidate(); Inner.Invalidate(); };
            Inner.LostFocus += delegate { Invalidate(); Inner.Invalidate(); };
            Controls.Add(Inner);

            Click += delegate { Inner.Focus(); };
            UpdateStyles();
        }

        protected override void OnLayout(LayoutEventArgs levent)
        {
            base.OnLayout(levent);
            float dpi = 1f;
            if (IsHandleCreated)
            {
                using (Graphics g = CreateGraphics()) dpi = g.DpiX / 96f;
            }
            int padX = Math.Max(8, (int)Math.Round(10 * dpi));
            int suffixReserve = string.IsNullOrEmpty(suffixText) ? 0 : Math.Max(30, (int)Math.Round(34 * dpi));
            int innerW = Math.Max(20, Width - padX * 2 - suffixReserve);
            int innerH = Inner.PreferredHeight;
            int innerY = Math.Max(2, (Height - innerH) / 2);
            Inner.SetBounds(padX, innerY, innerW, innerH);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            float dpi = g.DpiX / 96f;
            int radius = Math.Max(4, (int)Math.Round(6 * dpi));
            Color border = Inner.Focused ? Theme.BorderFocus : Theme.BorderControl;

            var rect = new Rectangle(0, 0, Width - 1, Height - 1);
            using (GraphicsPath path = Theme.CreateRoundRect(rect, radius))
            using (var fill = new SolidBrush(Theme.BgField))
            using (var pen = new Pen(border, 1f))
            {
                g.FillPath(fill, path);
                g.DrawPath(pen, path);
            }

            if (!string.IsNullOrEmpty(suffixText))
            {
                int reserve = Math.Max(30, (int)Math.Round(34 * dpi));
                var suffixRect = new Rectangle(Width - reserve - 6, 0, reserve, Height);
                TextRenderer.DrawText(g, suffixText, Font, suffixRect, Theme.InkMuted,
                    TextFormatFlags.Right | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);
            }
        }
    }

    sealed class DarkToggle : CheckBox
    {
        public DarkToggle()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            AutoSize = false;
            Cursor = Cursors.Hand;
            UpdateStyles();
        }

        protected override bool ShowFocusCues { get { return false; } }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            float dpi = g.DpiX / 96f;
            int trackW = Math.Max(32, (int)Math.Round(36 * dpi));
            int trackH = Math.Max(18, (int)Math.Round(20 * dpi));
            int trackX = 2;
            int trackY = (Height - trackH) / 2;

            var trackRect = new Rectangle(trackX, trackY, trackW, trackH);
            Color trackFill = Checked ? Theme.Accent : Theme.BgField;
            Color trackBorder = Checked ? Theme.Accent : (Focused ? Theme.BorderFocus : Theme.BorderControl);
            Color thumbColor = Checked ? Theme.AccentInk : Theme.InkSecondary;

            using (GraphicsPath path = Theme.CreateRoundRect(trackRect, trackH / 2))
            using (var fill = new SolidBrush(trackFill))
            using (var pen = new Pen(trackBorder, 1f))
            {
                g.FillPath(fill, path);
                g.DrawPath(pen, path);
            }

            int margin = Math.Max(3, (int)Math.Round(3 * dpi));
            int thumbSize = trackH - margin * 2;
            int thumbX = Checked ? (trackRect.Right - margin - thumbSize) : (trackRect.Left + margin);
            int thumbY = trackRect.Top + margin;
            using (var thumb = new SolidBrush(thumbColor))
                g.FillEllipse(thumb, thumbX, thumbY, thumbSize, thumbSize);

            int textX = trackRect.Right + Math.Max(8, (int)Math.Round(9 * dpi));
            var textRect = new Rectangle(textX, 0, Math.Max(1, Width - textX), Height);
            TextRenderer.DrawText(g, Text ?? "", Font, textRect, Enabled ? (Checked ? Theme.InkPrimary : Theme.InkSecondary) : Theme.InkMuted,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
        }
    }

    sealed class MiniProgressBar : Control
    {
        float value01;
        Color barColor = Theme.Accent;

        public float Value01
        {
            get { return value01; }
            set
            {
                float clamped = Math.Max(0f, Math.Min(1f, value));
                if (Math.Abs(value01 - clamped) < 0.004f) return;
                value01 = clamped;
                Invalidate();
            }
        }

        public Color BarColor
        {
            get { return barColor; }
            set
            {
                if (barColor == value) return;
                barColor = value;
                Invalidate();
            }
        }

        public MiniProgressBar()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            TabStop = false;
            UpdateStyles();
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            var track = new Rectangle(0, 0, Width - 1, Height - 1);
            if (track.Width <= 2 || track.Height <= 2) return;
            int radius = Math.Max(2, Height / 2);

            using (GraphicsPath tp = Theme.CreateRoundRect(track, radius))
            using (var tFill = new SolidBrush(Theme.BgField))
            using (var tBorder = new Pen(Theme.BorderSubtle, 1f))
            {
                g.FillPath(tFill, tp);
                g.DrawPath(tBorder, tp);
            }

            int fillW = (int)Math.Round((Width - 2) * value01);
            if (fillW > 2)
            {
                var fillRect = new Rectangle(1, 1, fillW, Math.Max(2, Height - 2));
                using (GraphicsPath fp = Theme.CreateRoundRect(fillRect, Math.Max(2, (Height - 2) / 2)))
                using (var brush = new SolidBrush(barColor))
                    g.FillPath(brush, fp);
            }
        }
    }

    sealed class FilterChip : Control
    {
        bool selected;
        bool hovered;
        public string ValueTag = "";

        public bool Selected
        {
            get { return selected; }
            set
            {
                if (selected == value) return;
                selected = value;
                Invalidate();
            }
        }

        public FilterChip()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            Cursor = Cursors.Hand;
            TabStop = true;
            UpdateStyles();
        }

        protected override void OnTextChanged(EventArgs e)
        {
            base.OnTextChanged(e);
            Invalidate();
        }

        protected override void OnMouseEnter(EventArgs e)
        {
            hovered = true;
            Invalidate();
            base.OnMouseEnter(e);
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            hovered = false;
            Invalidate();
            base.OnMouseLeave(e);
        }

        protected override bool IsInputKey(Keys keyData)
        {
            return keyData == Keys.Enter || keyData == Keys.Space || base.IsInputKey(keyData);
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Enter || e.KeyCode == Keys.Space)
            {
                OnClick(EventArgs.Empty);
                e.Handled = true;
            }
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            var rect = new Rectangle(0, 0, Width - 1, Height - 1);
            if (rect.Width <= 2 || rect.Height <= 2) return;
            int radius = Math.Max(4, Height / 2);

            Color bg = selected ? Theme.AccentSoft : (hovered ? Theme.BgFieldHover : Theme.BgField);
            Color border = Focused && ShowFocusCues ? Theme.BorderFocus : selected ? Theme.AccentBorder : (hovered ? Theme.BorderControl : Theme.BorderSubtle);
            Color ink = selected ? Theme.Accent : (hovered ? Theme.InkPrimary : Theme.InkSecondary);

            using (GraphicsPath path = Theme.CreateRoundRect(rect, radius))
            using (var fill = new SolidBrush(bg))
            using (var pen = new Pen(border, 1f))
            {
                g.FillPath(fill, path);
                g.DrawPath(pen, path);
            }

            TextRenderer.DrawText(g, Text ?? "", Font, ClientRectangle, ink,
                TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
        }
    }

    sealed class PresetCard : Control
    {
        public string ResId;
        public string TitleText = "";
        public string TagText = "";
        public string RenderLine = "";
        public string SummaryLine = "";
        public bool IsRecommended;

        bool selected;
        bool hovered;

        public bool Selected
        {
            get { return selected; }
            set
            {
                if (selected == value) return;
                selected = value;
                Invalidate();
            }
        }

        public PresetCard()
        {
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint, true);
            Cursor = Cursors.Hand;
            TabStop = true;
            UpdateStyles();
        }

        protected override void OnMouseEnter(EventArgs e)
        {
            hovered = true;
            Invalidate();
            base.OnMouseEnter(e);
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            hovered = false;
            Invalidate();
            base.OnMouseLeave(e);
        }

        protected override bool IsInputKey(Keys keyData)
        {
            return keyData == Keys.Enter || keyData == Keys.Space || base.IsInputKey(keyData);
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Enter || e.KeyCode == Keys.Space)
            {
                OnClick(EventArgs.Empty);
                e.Handled = true;
            }
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Theme.PaintParentBackground(this, g);

            g.SmoothingMode = SmoothingMode.AntiAlias;
            float dpi = g.DpiX / 96f;
            int radius = Math.Max(6, (int)Math.Round(10 * dpi));
            var rect = new Rectangle(0, 0, Width - 1, Height - 1);
            if (rect.Width <= 4 || rect.Height <= 4) return;

            Color bgTop = selected ? Color.FromArgb(20, 48, 52) : (hovered ? Theme.BgSurfaceAlt : Theme.BgField);
            Color bgBot = selected ? Color.FromArgb(15, 34, 42) : (hovered ? Theme.BgSurface : Theme.BgRowAlt);
            Color border = selected || (Focused && ShowFocusCues) ? Theme.Accent : (hovered ? Theme.BorderControl : (IsRecommended ? Theme.AccentBorder : Theme.BorderSubtle));

            using (GraphicsPath path = Theme.CreateRoundRect(rect, radius))
            {
                using (var grad = new LinearGradientBrush(rect, bgTop, bgBot, LinearGradientMode.Vertical))
                    g.FillPath(grad, path);
                using (var pen = new Pen(border, selected ? 1.5f : 1f))
                    g.DrawPath(pen, path);
            }

            bool compact = Width < (int)Math.Round(220 * dpi);
            bool tight = Width < (int)Math.Round(180 * dpi);
            int pad = tight ? Math.Max(7, (int)Math.Round(8 * dpi)) : (compact ? Math.Max(8, (int)Math.Round(10 * dpi)) : Math.Max(10, (int)Math.Round(12 * dpi)));
            int badgeW = tight ? Math.Max(58, (int)Math.Round(62 * dpi)) : (compact ? Math.Max(66, (int)Math.Round(70 * dpi)) : Math.Max(78, (int)Math.Round(84 * dpi)));
            int badgeH = Math.Max(18, (int)Math.Round(20 * dpi));
            var badgeRect = new Rectangle(Width - pad - badgeW, pad, badgeW, badgeH);
            Color bFill = selected ? Theme.Accent : (IsRecommended ? Theme.AccentSoft : Theme.BgSurfaceAlt);
            Color bBorder = selected ? Theme.Accent : (IsRecommended ? Theme.AccentBorder : Theme.BorderSubtle);
            Color bInk = selected ? Theme.AccentInk : (IsRecommended ? Theme.Accent : Theme.InkSecondary);
            string badgeStr = selected ? (IsRecommended ? UiLang.T("推荐已选", "✓ Active") : UiLang.T("已选择", "Active")) : TagText;

            Font bFont = Theme.CachedFont(Font.FontFamily, tight ? 7.0f : 7.6f, FontStyle.Bold);
            using (GraphicsPath bp = Theme.CreateRoundRect(badgeRect, badgeH / 2))
            using (var pen = new Pen(bBorder, 1f))
            {
                g.FillPath(Theme.Brush(bFill), bp);
                g.DrawPath(pen, bp);
            }
            TextRenderer.DrawText(g, badgeStr, bFont, badgeRect, bInk,
                TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);

            Font titleFont = Theme.CachedFont(Font.FontFamily, tight ? 9.3f : 10.5f, FontStyle.Bold);
            Font subFont = Theme.CachedFont(Font.FontFamily, tight ? 7.6f : 8.2f, FontStyle.Regular);
            var titleRect = new Rectangle(pad, pad - 1, Math.Max(20, badgeRect.Left - pad - 6), Math.Max(20, (int)Math.Round(22 * dpi)));
            TextRenderer.DrawText(g, TitleText, titleFont, titleRect, selected ? Theme.Accent : Theme.InkPrimary,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);

            int y2 = pad + Math.Max(24, (int)Math.Round(26 * dpi));
            var resRect = new Rectangle(pad, y2, Width - pad * 2, Math.Max(16, (int)Math.Round(18 * dpi)));
            TextRenderer.DrawText(g, RenderLine, subFont, resRect, Theme.InkSecondary,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);

            int y3 = y2 + (int)Math.Round(24 * dpi);
            var sumRect = new Rectangle(pad, y3, Width - pad * 2, Math.Max(16, Height - y3 - pad + 4));
            TextRenderer.DrawText(g, SummaryLine, subFont, sumRect, selected ? Theme.InkPrimary : Theme.InkMuted,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
        }
    }

    sealed class UntestedListView : Control
    {
        readonly List<SettingDef> rows = new List<SettingDef>();
        readonly Func<string, string> valueGetter;
        readonly Action<string, string> valueSetter;
        readonly Func<SettingDef, string> defaultLabel;
        readonly ToolTip toolTip;

        int scrollY;
        int hoverRow = -1;
        int hoverZone; // 0=none, 1=combo, 2=reset
        bool draggingThumb;
        int dragStartY;
        int dragStartScroll;
        string lastTip = "";

        public Func<string, string, string> Risk;

        public UntestedListView(Func<string, string> getter, Action<string, string> setter, ToolTip tip, Func<SettingDef, string> defaultLabel)
        {
            valueGetter = getter;
            valueSetter = setter;
            this.defaultLabel = defaultLabel;
            toolTip = tip;
            DoubleBuffered = true;
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw | ControlStyles.UserPaint | ControlStyles.Selectable, true);
            BackColor = Theme.BgSurface;
            UpdateStyles();
        }

        public void SetRows(List<SettingDef> filtered, bool keepPosition)
        {
            if (DarkPopupList.IsOpenFor(this)) DarkPopupList.CloseIfOpen();
            rows.Clear();
            if (filtered != null) rows.AddRange(filtered);
            scrollY = keepPosition ? Math.Min(scrollY, MaxScrollY()) : 0;
            hoverRow = -1;
            hoverZone = 0;
            Invalidate();
        }

        float ScaleFactor()
        {
            return Width > 0 ? Math.Max(0.8f, Width / 886f) : 1f;
        }

        int RowHeight()
        {
            return Math.Max(42, (int)Math.Round(46 * ScaleFactor()));
        }

        int ScrollbarWidth()
        {
            return Math.Max(10, (int)Math.Round(12 * ScaleFactor()));
        }

        int MaxScrollY()
        {
            return Math.Max(0, rows.Count * RowHeight() - Height + 4);
        }

        Rectangle GetComboRect(int rowTop)
        {
            float s = ScaleFactor();
            int rh = RowHeight();
            int ch = Math.Max(26, (int)Math.Round(30 * s));
            return new Rectangle((int)Math.Round(518 * s), rowTop + (rh - ch) / 2, (int)Math.Round(294 * s), ch);
        }

        Rectangle GetResetRect(int rowTop)
        {
            float s = ScaleFactor();
            int rh = RowHeight();
            int bh = Math.Max(24, (int)Math.Round(28 * s));
            return new Rectangle((int)Math.Round(818 * s), rowTop + (rh - bh) / 2, (int)Math.Round(28 * s), bh);
        }

        Rectangle GetThumbRect()
        {
            int maxScroll = MaxScrollY();
            int sw = ScrollbarWidth();
            int trackH = Math.Max(1, Height - 6);
            int totalH = Math.Max(1, rows.Count * RowHeight());
            int thumbH = Math.Max(24, (int)Math.Round(trackH * (Height / (double)totalH)));
            int thumbY = 3 + (maxScroll > 0 ? (int)Math.Round((trackH - thumbH) * (scrollY / (double)maxScroll)) : 0);
            return new Rectangle(Width - sw - 2, thumbY, sw - 2, thumbH);
        }

        void SetScrollY(int next)
        {
            int clamped = Math.Max(0, Math.Min(MaxScrollY(), next));
            if (clamped == scrollY) return;
            int offset = scrollY - clamped;
            scrollY = clamped;
            DarkPopupList.FollowAnchor(this, offset);
            Invalidate();
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            if (rows != null) SetScrollY(scrollY);
        }

        void InvalidateRow(int idx)
        {
            if (idx < 0 || idx >= rows.Count) return;
            int rh = RowHeight();
            int y = idx * rh - scrollY;
            if (y + rh < 0 || y > Height) return;
            Invalidate(new Rectangle(0, y, Width, rh));
        }

        string GetDisplayLabel(SettingDef def, string value)
        {
            if (string.IsNullOrEmpty(value) || value.Equals("default", StringComparison.OrdinalIgnoreCase))
                return defaultLabel(def);
            for (int i = 0; i < def.Choices.Length; i++)
            {
                if (string.Equals(def.Choices[i].Value, value, StringComparison.OrdinalIgnoreCase))
                    return def.Choices[i].Display;
            }
            return value;
        }

        protected override void OnMouseWheel(MouseEventArgs e)
        {
            base.OnMouseWheel(e);
            HandleMouseWheel(e.Delta);
        }

        public void HandleMouseWheel(int delta)
        {
            if (MaxScrollY() > 0 && delta != 0)
                SetScrollY(scrollY - (int)Math.Round(RowHeight() * 2.0 * delta / 120));
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            base.OnMouseLeave(e);
            int prev = hoverRow;
            hoverRow = -1;
            hoverZone = 0;
            Cursor = Cursors.Default;
            InvalidateRow(prev);
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            base.OnMouseMove(e);
            if (draggingThumb)
            {
                int maxScroll = MaxScrollY();
                int trackH = Math.Max(1, Height - 6);
                int thumbH = GetThumbRect().Height;
                int movable = Math.Max(1, trackH - thumbH);
                int dy = e.Y - dragStartY;
                SetScrollY(dragStartScroll + (int)Math.Round(dy * (maxScroll / (double)movable)));
                return;
            }

            int maxS = MaxScrollY();
            if (maxS > 0 && e.X >= Width - ScrollbarWidth() - 4)
            {
                Cursor = Cursors.Default;
                return;
            }

            int rh = RowHeight();
            int idx = (e.Y + scrollY) / rh;
            if (idx < 0 || idx >= rows.Count) idx = -1;

            int zone = 0;
            if (idx >= 0)
            {
                int rowTop = idx * rh - scrollY;
                if (GetComboRect(rowTop).Contains(e.Location)) zone = 1;
                else if (GetResetRect(rowTop).Contains(e.Location))
                {
                    string v = valueGetter(rows[idx].Key);
                    if (!string.Equals(v, "default", StringComparison.OrdinalIgnoreCase)) zone = 2;
                }
            }

            if (idx != hoverRow || zone != hoverZone)
            {
                int prev = hoverRow;
                hoverRow = idx;
                hoverZone = zone;
                InvalidateRow(prev);
                InvalidateRow(idx);
                Cursor = zone > 0 ? Cursors.Hand : Cursors.Default;

                if (toolTip != null)
                {
                    string tip = "";
                    if (idx >= 0)
                    {
                        SettingDef d = rows[idx];
                        tip = zone == 2 ? UiLang.Format("恢复「{0}」为默认值", "Reset '{0}' to default", d.Label) : (d.Description + "  [" + d.Key + "]");
                        string warning = Risk == null ? "" : Risk(d.Key, valueGetter(d.Key));
                        if (zone != 2 && warning != "") tip += Environment.NewLine + warning;
                    }
                    if (tip != lastTip)
                    {
                        lastTip = tip;
                        toolTip.SetToolTip(this, tip);
                    }
                }
            }
        }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            base.OnMouseDown(e);
            Focus();
            if (e.Button != MouseButtons.Left) return;

            int maxS = MaxScrollY();
            if (maxS > 0 && e.X >= Width - ScrollbarWidth() - 4)
            {
                Rectangle thumb = GetThumbRect();
                if (e.Y >= thumb.Top && e.Y <= thumb.Bottom)
                {
                    draggingThumb = true;
                    dragStartY = e.Y;
                    dragStartScroll = scrollY;
                }
                else
                {
                    SetScrollY(scrollY + (e.Y < thumb.Top ? -Height + RowHeight() : Height - RowHeight()));
                }
                return;
            }

            int rh = RowHeight();
            int idx = (e.Y + scrollY) / rh;
            if (idx < 0 || idx >= rows.Count) return;

            SettingDef def = rows[idx];
            int rowTop = idx * rh - scrollY;
            string curVal = valueGetter(def.Key);
            bool modified = !string.Equals(curVal, "default", StringComparison.OrdinalIgnoreCase);

            if (modified && GetResetRect(rowTop).Contains(e.Location))
            {
                valueSetter(def.Key, "default");
                InvalidateRow(idx);
                return;
            }

            Rectangle comboRect = GetComboRect(rowTop);
            if (comboRect.Contains(e.Location))
            {
                if (DarkPopupList.WasJustClosedFor(this)) return;
                var list = new List<object>(def.Choices.Length);
                int selIdx = 0;
                for (int i = 0; i < def.Choices.Length; i++)
                {
                    list.Add(GetDisplayLabel(def, def.Choices[i].Value));
                    if (string.Equals(def.Choices[i].Value, curVal, StringComparison.OrdinalIgnoreCase))
                        selIdx = i;
                }
                Rectangle screenAnchor = RectangleToScreen(comboRect);
                SettingDef capturedDef = def;
                int capturedIdx = idx;
                DarkPopupList.ShowFor(this, screenAnchor, list, selIdx, Font, delegate(int picked)
                {
                    if (picked >= 0 && picked < capturedDef.Choices.Length)
                    {
                        valueSetter(capturedDef.Key, capturedDef.Choices[picked].Value);
                        InvalidateRow(capturedIdx);
                    }
                });
            }
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            base.OnMouseUp(e);
            draggingThumb = false;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.FillRectangle(Theme.Brush(Theme.BgSurface), ClientRectangle);

            if (rows.Count == 0)
            {
                TextRenderer.DrawText(g, UiLang.T("没有匹配项。清除筛选或换个关键词试试。", "No matching settings. Clear filters or try another keyword."), Font, ClientRectangle, Theme.InkMuted,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);
                return;
            }

            float s = ScaleFactor();
            float dpi = g.DpiX / 96f;
            int rh = RowHeight();
            bool hasScroll = MaxScrollY() > 0;
            int contentRight = hasScroll ? (Width - ScrollbarWidth() - 6) : Width;

            Font microFont = Theme.CachedFont(Font.FontFamily, 7.8f, FontStyle.Bold);
            Font boldFont = Theme.CachedFont(Font.FontFamily, 9.2f, FontStyle.Bold);
            Font smallFont = Theme.CachedFont(Font.FontFamily, 8.2f, FontStyle.Regular);

            int first = Math.Max(0, (scrollY + e.ClipRectangle.Top) / rh);
            int last = Math.Min(rows.Count - 1, (scrollY + e.ClipRectangle.Bottom) / rh);

            int catX = (int)Math.Round(12 * s);
            int catW = (int)Math.Round(92 * s);
            int catH = Math.Max(20, (int)Math.Round(22 * s));
            int nameX = (int)Math.Round(114 * s);
            int nameW = (int)Math.Round(312 * s);
            int whenX = (int)Math.Round(438 * s);
            int whenW = (int)Math.Round(68 * s);
            int whenH = Math.Max(18, (int)Math.Round(20 * s));
            int btnW = Math.Max(22, (int)Math.Round(24 * dpi));
            int comboRad = Math.Max(4, (int)Math.Round(6 * dpi));

            for (int i = first; i <= last; i++)
            {
                SettingDef def = rows[i];
                int top = i * rh - scrollY;
                Color rowBg = (i == hoverRow) ? Color.FromArgb(24, 33, 50) : ((i % 2 == 1) ? Theme.BgRowAlt : Theme.BgSurface);
                g.FillRectangle(Theme.Brush(rowBg), new Rectangle(0, top, contentRight, rh));

                string val = valueGetter(def.Key);
                bool modified = !string.Equals(val, "default", StringComparison.OrdinalIgnoreCase);

                g.SmoothingMode = SmoothingMode.AntiAlias;

                // Category badge
                var catRect = new Rectangle(catX, top + (rh - catH) / 2, catW, catH);
                using (GraphicsPath cp = Theme.CreateRoundRect(catRect, catH / 2))
                using (var pen = new Pen(Theme.BorderSubtle, 1f))
                {
                    g.FillPath(Theme.Brush(Theme.BgField), cp);
                    g.DrawPath(pen, cp);
                }
                TextRenderer.DrawText(g, def.CategoryDisplay, microFont, catRect, Theme.InkSecondary,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);

                // Title & description
                var titleRect = new Rectangle(nameX, top + (int)Math.Round(4 * s), nameW, (int)Math.Round(20 * s));
                TextRenderer.DrawText(g, def.Label, modified ? boldFont : Font, titleRect, modified ? Theme.Accent : Theme.InkPrimary,
                    TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);

                var descRect = new Rectangle(nameX, top + (int)Math.Round(24 * s), nameW, (int)Math.Round(17 * s));
                TextRenderer.DrawText(g, def.Key, smallFont, descRect, Theme.InkMuted,
                    TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);

                // When badge
                var whenRect = new Rectangle(whenX, top + (rh - whenH) / 2, whenW, whenH);
                bool isResetNote = def.WhenNote == "立即(重置)";
                bool restart = def.WhenNote == "下次启动";
                Color wBg = restart ? Theme.WarnBg : isResetNote ? Theme.InfoBg : Theme.BgField;
                Color wFg = restart ? Theme.WarnText : isResetNote ? Theme.InfoText : Theme.InkMuted;
                Color wBd = restart ? Theme.WarnBorder : isResetNote ? Color.FromArgb(46, 78, 118) : Theme.BorderSubtle;
                using (GraphicsPath wp = Theme.CreateRoundRect(whenRect, whenH / 2))
                using (var pen = new Pen(wBd, 1f))
                {
                    g.FillPath(Theme.Brush(wBg), wp);
                    g.DrawPath(pen, wp);
                }
                TextRenderer.DrawText(g, def.WhenNoteDisplay, microFont, whenRect, wFg,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix);

                // Value combo box
                Rectangle comboRect = GetComboRect(top);
                bool comboHot = (i == hoverRow && hoverZone == 1);
                Color cBorder = comboHot ? Theme.BorderFocus : (modified ? Theme.AccentBorder : Theme.BorderControl);
                using (GraphicsPath bp = Theme.CreateRoundRect(comboRect, comboRad))
                {
                    g.FillPath(Theme.Brush(Theme.BgField), bp);
                    GraphicsState savedClip = g.Save();
                    g.SetClip(bp, CombineMode.Intersect);
                    var arrowBox = new Rectangle(comboRect.Right - btnW, comboRect.Top + 1, btnW, comboRect.Height - 2);
                    g.FillRectangle(Theme.Brush(comboHot ? Theme.BgFieldHover : Theme.BgSurfaceAlt), arrowBox);
                    using (var sep = new Pen(Theme.BorderSubtle, 1f))
                        g.DrawLine(sep, arrowBox.Left, comboRect.Top + 1, arrowBox.Left, comboRect.Bottom - 1);
                    g.Restore(savedClip);
                    using (var pen = new Pen(cBorder, 1f))
                        g.DrawPath(pen, bp);
                }

                float cx = comboRect.Right - btnW * 0.5f;
                float cy = comboRect.Top + comboRect.Height * 0.5f;
                float dx = 3.6f * dpi;
                float dy = 1.9f * dpi;
                using (var arrowPen = new Pen(modified || comboHot ? Theme.Accent : Theme.InkSecondary, Math.Max(1.3f, 1.4f * dpi)) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
                {
                    g.DrawLines(arrowPen, new[]
                    {
                        new PointF(cx - dx, cy - dy * 0.5f),
                        new PointF(cx, cy + dy),
                        new PointF(cx + dx, cy - dy * 0.5f)
                    });
                }

                int padX = Math.Max(8, (int)Math.Round(9 * dpi));
                var valRect = new Rectangle(comboRect.Left + padX, comboRect.Top, Math.Max(10, comboRect.Width - btnW - padX - 4), comboRect.Height);
                bool risky = Risk != null && Risk(def.Key, val) != "";
                TextRenderer.DrawText(g, (risky ? "!  " : "") + GetDisplayLabel(def, val), Font, valRect, risky ? Theme.WarnText : Theme.InkPrimary,
                    TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);

                // Reset button (only when modified)
                if (modified)
                {
                    Rectangle rRect = GetResetRect(top);
                    bool resetHot = (i == hoverRow && hoverZone == 2);
                    if (resetHot)
                    {
                        using (GraphicsPath rp = Theme.CreateRoundRect(rRect, Math.Max(4, (int)Math.Round(6 * dpi))))
                        using (var pen = new Pen(Theme.BorderSubtle, 1f))
                        {
                            g.FillPath(Theme.Brush(Theme.BgSurfaceAlt), rp);
                            g.DrawPath(pen, rp);
                        }
                    }
                    int gs = Math.Max(12, (int)Math.Round(13 * dpi));
                    var gr = new RectangleF(rRect.Left + (rRect.Width - gs) * 0.5f, rRect.Top + (rRect.Height - gs) * 0.5f, gs, gs);
                    using (var rPen = new Pen(resetHot ? Theme.InkPrimary : Theme.InkSecondary, Math.Max(1.3f, 1.4f * dpi)) { StartCap = LineCap.Round, EndCap = LineCap.Round })
                    {
                        g.DrawArc(rPen, new RectangleF(gr.Left + 1.5f, gr.Top + 1.5f, gr.Width - 3f, gr.Height - 3f), 35, 275);
                        g.DrawLine(rPen, gr.Left + gr.Width * 0.14f, gr.Top + gr.Height * 0.24f, gr.Left + gr.Width * 0.42f, gr.Top + gr.Height * 0.24f);
                        g.DrawLine(rPen, gr.Left + gr.Width * 0.14f, gr.Top + gr.Height * 0.24f, gr.Left + gr.Width * 0.14f, gr.Top + gr.Height * 0.52f);
                    }
                }
            }

            // Custom slim scrollbar
            if (hasScroll)
            {
                int sw = ScrollbarWidth();
                g.FillRectangle(Theme.Brush(Theme.BgSidebar), new Rectangle(Width - sw - 3, 0, sw + 3, Height));
                Rectangle thumb = GetThumbRect();
                g.SmoothingMode = SmoothingMode.AntiAlias;
                using (GraphicsPath tp = Theme.CreateRoundRect(thumb, Math.Max(3, thumb.Width / 2)))
                    g.FillPath(Theme.Brush(draggingThumb ? Theme.Accent : Theme.BorderControl), tp);
            }
        }
    }

    static class GameSession
    {
        // Runtime shutdown runs suspend callbacks (<=1 s), drains async game saves (<=5 s),
        // and flushes pipeline caches/controller state. Give windowed game processes a full
        // 10 s graceful exit budget before force-killing; headless/unwindowed stubs fall back
        // to 3.5 s once no closeable window appears.
        const int GracefulWindowExitTimeoutMs = 10000;
        const int HeadlessProcessExitTimeoutMs = 3500;

        // Pin the processes from this launch only. Never select another session by image path.
        public static void Stop(Process script)
        {
            var children = new List<Process>();
            try
            {
                if (script.HasExited) return;
                DateTime started = script.StartTime;
                Stopwatch timer = Stopwatch.StartNew();
                var seen = new HashSet<int>();
                var closing = new HashSet<int>();
                do
                {
                    // The user can press Stop while PowerShell is still starting the game.
                    if (script.HasExited) return;
                    foreach (int id in NativeMethods.GetDescendantProcessIds(script.Id))
                    {
                        if (seen.Contains(id)) continue;
                        Process child = null;
                        try
                        {
                            child = Process.GetProcessById(id);
                            if (child.Handle == IntPtr.Zero || child.StartTime < started || child.HasExited) continue;
                            seen.Add(id);
                            children.Add(child);
                            child = null;
                        }
                        catch (Exception ex) { Debug.WriteLine(ex.Message); }
                        finally { if (child != null) child.Dispose(); }
                    }
                    foreach (Process child in children)
                    {
                        try
                        {
                            if (child.HasExited || closing.Contains(child.Id)) continue;
                            child.Refresh();
                            if (child.MainWindowHandle != IntPtr.Zero && child.CloseMainWindow()) closing.Add(child.Id);
                        }
                        catch (Exception ex) { Debug.WriteLine(ex.Message); }
                    }
                    if (script.WaitForExit(150)) return;
                } while (timer.ElapsedMilliseconds < (closing.Count > 0 ? GracefulWindowExitTimeoutMs : HeadlessProcessExitTimeoutMs));

                foreach (Process child in children)
                {
                    try { if (!child.HasExited) child.Kill(); }
                    catch (Exception ex) { Debug.WriteLine(ex.Message); }
                }
                // Allow the script to flush stderr and save the session log after a forced stop.
                if (!script.WaitForExit(2000) && !script.HasExited) script.Kill();
            }
            catch (InvalidOperationException) { } // The exit callback may already have disposed the process.
            catch (System.ComponentModel.Win32Exception ex) { Debug.WriteLine(ex.Message); }
            finally { foreach (Process child in children) child.Dispose(); }
        }
    }

    sealed class MainWindow : Form
    {
        const string GameExe = "game_scarlett_master.exe";
        static readonly Regex OptionLine = new Regex(@"^\s*([A-Za-z0-9_]+)\s*=(.*)$");
        static readonly Regex SectionLine = new Regex(@"^\s*\[([^\]]+)\]\s*(?:[;#].*)?$");

        static readonly string[] InputValues = { "auto", "mnk", "sdl", "xbox", "playstation" };
        static readonly string[] PromptValues = { "auto", "keys", "xbox", "playstation" };
        static readonly string[] QueueValues = { "single", "default" };
        static readonly string[] CpuPriorityValues = { "normal", "abovenormal", "high" };
        static readonly string[] DisplayModeValues = { "default", "borderless", "windowed" };
        static readonly string[] RecordPriorityLevelValues = { "2", "1" };
        static readonly string[] CopyEnhancedBarrierValues = { "auto", "off", "on" };
        static readonly string[] AmdFastFpValues = { "auto", "safe", "full", "off" };
        static readonly string[] NativeFp16Values = { "auto", "on", "fast", "off" };
        static readonly string[] AutoOnOffValues = { "auto", "on", "off" };
        static readonly string[] FramePacingValues = { "adaptive", "even", "off" };
        static readonly string[] SwapchainBufferValues = { "3", "2", "4" };
        static readonly string[] XefgMultValues = { "2", "3", "4", "6" };
        static readonly string[] AnisotropyValues = { "default", "off", "2x", "4x", "8x", "16x" };
        static readonly string[] FsrVersionValues = { "auto", "3", "4" };
        static readonly string[] DstoragePriorityValues = { "auto", "normal", "below" };
        static readonly string[] DualSenseTriggerStyleValues = { "auto", "enhanced", "game", "off" };
        static readonly string[] DualSenseSpeakerDbValues = { "auto", "-12", "-6", "-3", "0", "3", "6" };
        static readonly string[] DualSenseSideIntensityValues = { "same", "strong", "medium", "weak", "off" };
        static readonly string[] ConsolePresetValues = F10SettingsCatalog.RenderPresetIds;
        static readonly string[] MipBiasValues = { "auto-soft", "auto", "off", "-0.5", "-1.0", "-1.5", "-2.0" };
        static readonly string[] DlssPresetValues = { "auto", "k", "l", "m", "j", "f", "e" };
        static readonly string[] DlssBiasMaskValues = { "auto", "title", "fallback", "off" };
        static readonly string[] FgCameraModeValues = { "real", "synced", "projection" };
        static readonly string[] FgBackendValues = { "auto", "ngx", "streamline" };
        static readonly string[] NrScaleValues = { "1.0", "0.75", "0.67", "0.5" };
        static readonly string[] NrReuseValues = { "0", "1", "2", "3" };
        static readonly string[] FrameLatencyValues = { "default", "1", "2", "3" };
        static readonly string[] TitlePriorityMaxValues = { "off", "auto", "0", "1" };
        static readonly string[] Rdna3WireNoConservativeValues = { "off", "rdna3", "auto", "on" };
        static readonly string[] Rdna3LodCrossfadeValues = { "off", "dissolve", "nodrop" };
        static readonly string[] TexBlockMbValues = { "default", "auto", "32", "64" };
        static readonly string[] AliasTiledAmdValues = { "off", "auto", "on" };
        static readonly string[] AliasOverlapLimitValues = { "default", "off", "2", "4", "8" };
        static readonly SettingChoice[] TitlePriorityMaxChoices =
        {
            new SettingChoice("off", "关（保持游戏默认）", "Off (Stock Title)"),
            new SettingChoice("auto", "自动（≤12 线程压回 Normal 保音频）", "Auto (<=12T Normal, Keep Audio 15)"),
            new SettingChoice("0", "0 · 封顶 Normal", "0 · Cap at Normal"),
            new SettingChoice("1", "1 · 封顶 AboveNormal", "1 · Cap at AboveNormal")
        };
        static readonly SettingChoice[] Rdna3WireNoConservativeChoices =
        {
            new SettingChoice("off", "关（默认）", "Off (Default)"),
            new SettingChoice("rdna3", "仅 RDNA 3 (rdna3)", "RDNA 3 Only (rdna3)"),
            new SettingChoice("auto", "自动 (auto · RDNA 3)", "Auto (RDNA 3)"),
            new SettingChoice("on", "开 (on · RDNA 3)", "On (RDNA 3)")
        };
        static readonly SettingChoice[] Rdna3LodCrossfadeChoices =
        {
            new SettingChoice("off", "关（默认）", "Off (Default)"),
            new SettingChoice("dissolve", "溶解过渡 (dissolve)", "Dissolve (dissolve)"),
            new SettingChoice("nodrop", "不丢弃像素 (nodrop)", "No Discard (nodrop)")
        };
        static readonly SettingChoice[] TexBlockMbChoices =
        {
            new SettingChoice("default", "默认 (64 MiB)", "Default (64 MiB)"),
            new SettingChoice("auto", "自动（小显存 32 MiB）", "Auto (32 MiB on Small VRAM)"),
            new SettingChoice("32", "32 MiB（小显存）", "32 MiB (Small VRAM)"),
            new SettingChoice("64", "64 MiB（标准）", "64 MiB (Standard)")
        };
        static readonly SettingChoice[] AliasTiledAmdChoices =
        {
            new SettingChoice("off", "关（默认）", "Off (Default)"),
            new SettingChoice("auto", "自动（小显存启用）", "Auto (Small VRAM)"),
            new SettingChoice("on", "开（强制启用 · RDNA 4 禁用）", "On (Disabled on RDNA 4)")
        };
        static readonly SettingChoice[] AliasOverlapLimitChoices =
        {
            new SettingChoice("default", "默认（跟随平铺开关）", "Default (Follow Tiled)"),
            new SettingChoice("off", "无限制 (off)", "Unlimited (off)"),
            new SettingChoice("2", "2"),
            new SettingChoice("4", "4"),
            new SettingChoice("8", "8")
        };
        static readonly SettingChoice[] LargePagesChoices =
        {
            new SettingChoice("off", "关", "Off"),
            new SettingChoice("auto", "自动（有权限时启用）", "Auto (when privileged)"),
            new SettingChoice("on", "开（强制尝试，失败回退）", "On (try, fallback to normal)")
        };
        static readonly SettingChoice[] ConsolePresetChoices = Array.ConvertAll(ConsolePresetValues,
            id => new SettingChoice(id, () => F10SettingsCatalog.BuildRenderPreset(id).Title));
        static readonly SettingChoice[] MipBiasChoices =
        {
            new SettingChoice("auto-soft", "自动柔和 (auto-soft)", "Auto Soft (auto-soft)"),
            new SettingChoice("auto", "自动激进 (auto)", "Auto (auto)"),
            new SettingChoice("off", "关闭 (off)", "Off (off)"),
            new SettingChoice("-0.5", "-0.5"),
            new SettingChoice("-1.0", "-1.0"),
            new SettingChoice("-1.5", "-1.5"),
            new SettingChoice("-2.0", "-2.0")
        };
        static readonly SettingChoice[] DlssPresetChoices =
        {
            new SettingChoice("auto", "自动 (M/L/K)", "Auto (M/L/K)"),
            new SettingChoice("k", "K (Transformer)"),
            new SettingChoice("l", "L (Ultra Perf)"),
            new SettingChoice("m", "M (Perf)"),
            new SettingChoice("j", "J"),
            new SettingChoice("f", "F"),
            new SettingChoice("e", "E")
        };
        static readonly SettingChoice[] DlssBiasMaskChoices =
        {
            new SettingChoice("auto", "自动", "Auto"),
            new SettingChoice("title", "游戏遮罩 (title)", "Title Mask (title)"),
            new SettingChoice("fallback", "合成遮罩 (仅 RR)", "Fallback Mask (RR only)"),
            new SettingChoice("off", "关闭 (off)", "Off (off)")
        };
        static readonly SettingChoice[] FgCameraModeChoices =
        {
            new SettingChoice("real", "真实相机 (real)", "Real Camera (real)"),
            new SettingChoice("synced", "同步相机 (real 别名)", "Synced (alias of real)"),
            new SettingChoice("projection", "仅投影 (仅 Streamline)", "Projection (Streamline only)")
        };
        static readonly SettingChoice[] FgBackendChoices =
        {
            new SettingChoice("auto", "自动", "Auto"),
            new SettingChoice("ngx", "NGX (内置)", "NGX (Built-in)"),
            new SettingChoice("streamline", "Streamline")
        };
        static readonly SettingChoice[] AutoOnOffChoices =
        {
            new SettingChoice("auto", "自动", "Auto"),
            new SettingChoice("on", "开", "On"),
            new SettingChoice("off", "关", "Off")
        };
        static readonly SettingChoice[] VramReserveChoices =
        {
            new SettingChoice("auto", "自动 (<10 GiB 开启)", "Auto (<10 GiB VRAM)"),
            new SettingChoice("on", "开", "On"),
            new SettingChoice("off", "关", "Off")
        };
        static readonly SettingChoice[] CleanShadowsChoices =
        {
            new SettingChoice("auto", "自动 (RDNA 4)", "Auto (RDNA 4)"),
            new SettingChoice("on", "开", "On"),
            new SettingChoice("off", "关", "Off")
        };
        static readonly SettingChoice[] FrameLatencyChoices =
        {
            new SettingChoice("default", "默认", "Default"),
            new SettingChoice("1", "1 帧", "1 Frame"),
            new SettingChoice("2", "2 帧", "2 Frames"),
            new SettingChoice("3", "3 帧", "3 Frames")
        };
        static readonly SettingChoice[] NrScaleChoices =
        {
            new SettingChoice("1.0", "1.0x"),
            new SettingChoice("0.75", "0.75x"),
            new SettingChoice("0.67", "0.67x"),
            new SettingChoice("0.5", "0.5x")
        };
        static readonly SettingChoice[] NrReuseChoices =
        {
            new SettingChoice("0", "0 帧", "0 Frames"),
            new SettingChoice("1", "1 帧", "1 Frame"),
            new SettingChoice("2", "2 帧", "2 Frames"),
            new SettingChoice("3", "3 帧", "3 Frames")
        };
        static readonly string[] ExternalDllFallbackList = {
            "D3D12/D3D12Core.dll",
            "D3D12/d3d12SDKLayers.dll",
            "dlss/nvngx_dlss.dll",
            "dlss/nvngx_dlssd.dll",
            "dlss/nvngx_dlssg.dll",
            "msvcp140.dll",
            "vcruntime140.dll",
            "vcruntime140_1.dll"
        };
        static readonly Regex AnsiEscapeRegex = new Regex(@"\x1B\[[0-9;?]*[ -/]*[@-~]", RegexOptions.Compiled);
        static readonly SettingChoice[] KeptMipsChoices =
        {
            new SettingChoice("default", "默认 (≤512 MB)"),
            new SettingChoice("0", "0 MB（禁用常驻）"),
            new SettingChoice("1024", "1024 MB (12G 卡)"),
            new SettingChoice("2048", "2048 MB（20G 推荐）"),
            new SettingChoice("3072", "3072 MB (20G 高)"),
            new SettingChoice("4096", "4096 MB (24G)")
        };

        static readonly string LauncherDirectory = Path.GetDirectoryName(typeof(MainWindow).Assembly.Location);
        static readonly string CinderRoot = Path.Combine(LauncherDirectory, "Cinder");
        static readonly string OptionsPath = Path.Combine(CinderRoot, "options.ini");
        static readonly string GameDirFile = Path.Combine(CinderRoot, "game-dir.txt");
        static readonly string ControlsPath = Path.Combine(CinderRoot, "controls.ini");

        readonly string statePath = Path.Combine(LauncherDirectory, "launcher-settings.xml");
        string settingsIniPath;

        // 与 WinForms 构造并行，只读本机信息；不在工作线程创建或修改控件。
        sealed class StartupHardware
        {
            public string Gpu, Cpu, Version, VersionHint, RecommendedId;
            public int Vram, Ram, Threads;
            public HardwareProfile Profile;

            public StartupHardware()
            {
                Version = HardwareInfo.ReadRuntimeVersion(CinderRoot, out VersionHint);
                Profile = HardwareInfo.DetectHardwareProfile();
                Gpu = Profile.GpuName;
                Cpu = Profile.CpuName;
                Vram = Profile.VramGb;
                Ram = Profile.RamGb;
                Threads = Profile.LogicalThreads;
                RecommendedId = Profile.Tier == LowSpecTier.HandheldUma ? "series-s"
                    : F10SettingsCatalog.RecommendedPresetId(Profile.IsUma ? 0 : Vram, Ram, Threads);
            }
        }

        readonly Task<StartupHardware> hardware =
            Task.Factory.StartNew(() => new StartupHardware());
        readonly ToolTip hints = new ToolTip { AutoPopDelay = 15000, ShowAlways = true };
        readonly List<Action> langUpdaters = new List<Action>();
        readonly List<DarkComboBox> allCombos = new List<DarkComboBox>();
        DarkButton langToggleBtn;
        PillBadge verBadge;
        readonly Font fontTitle;
        readonly Font fontHeading;
        readonly Font fontBold;
        readonly Font fontSmall;
        readonly Font fontMicro;
        readonly Icon appIcon;
        readonly Icon appSmallIcon;
        readonly Bitmap appEmblemBitmap;

        readonly NavItemButton[] navButtons = new NavItemButton[4];
        readonly Panel[] tabPages = new Panel[4];

        // Header controls
        readonly Label headerTitle = new Label();
        readonly Label headerSubtitle = new Label();
        readonly PillBadge runSummaryBadge = new PillBadge();
        readonly PillBadge pictureModifiedBadge = new PillBadge();
        readonly PillBadge controlsProfileBadge = new PillBadge();
        readonly PillBadge untestedModifiedBadge = new PillBadge();
        DarkButton openLogHeaderBtn;
        DarkButton resetPictureBtn;
        DarkButton resetControlsBtn;
        DarkButton resetUntestedBtn;

        // Sidebar status & telemetry
        readonly Label runtimeStatusLabel = new Label();
        Color runtimeDotColor = Theme.Accent;
        Panel runtimeDotPanel;
        readonly Label physMemLabel = new Label();
        readonly MiniProgressBar physMemBar = new MiniProgressBar();
        readonly Label commitMemLabel = new Label();
        readonly MiniProgressBar commitMemBar = new MiniProgressBar();
        readonly Label memAdvisoryBadge = new Label();

        // Page 1: 启动与运行
        CardPanel dirCardPanel;
        readonly DarkTextBox gameBox = new DarkTextBox("游戏目录", "拖入或选择包含 game_scarlett_master.exe 的文件夹…", "");
        readonly DarkTextBox budgetBox = new DarkTextBox("流式预算，单位 MB", "default", "MB");
        readonly DarkTextBox cardBudgetBox = new DarkTextBox("显存上限，单位 MB", "default", "MB");
        TextBox game { get { return gameBox.Inner; } }
        TextBox budget { get { return budgetBox.Inner; } }
        TextBox cardBudget { get { return cardBudgetBox.Inner; } }
        readonly PillBadge gameDirStatusBadge = new PillBadge();
        readonly DarkComboBox mode = new DarkComboBox();
        readonly DarkComboBox rateRun = new DarkComboBox();
        readonly DarkComboBox input = new DarkComboBox();
        readonly DarkComboBox prompts = new DarkComboBox();
        readonly DarkComboBox threads = new DarkComboBox();
        readonly DarkComboBox gpuQueue = new DarkComboBox();
        readonly DarkComboBox cpuPriority = new DarkComboBox();
        readonly DarkComboBox displayMode = new DarkComboBox();
        readonly DarkComboBox fsrFgVersion = new DarkComboBox();
        readonly DarkToggle fsrProxy = new DarkToggle();
        readonly DarkToggle lowRamGuard = new DarkToggle();
        readonly DarkComboBox framePacing = new DarkComboBox();
        readonly DarkComboBox swapchainBuffers = new DarkComboBox();
        readonly DarkComboBox xefgMult = new DarkComboBox();
        readonly DarkToggle xefgUnlock = new DarkToggle();
        readonly DarkToggle physicalKeys = new DarkToggle();
        readonly DarkToggle pauseMenu = new DarkToggle();
        readonly DarkComboBox largePages = new DarkComboBox();
        readonly DarkToggle diagnoseGpu = new DarkToggle();
        readonly DarkToggle xefgPacing = new DarkToggle();
        readonly DarkComboBox anisotropy = new DarkComboBox();
        readonly DarkComboBox fsrVersion = new DarkComboBox();
        readonly DarkComboBox rtStagePostBuild = new DarkComboBox();
        readonly DarkToggle placedUnmapEvict = new DarkToggle();
        readonly DarkToggle recordPool = new DarkToggle();
        readonly DarkToggle d16DepthBias = new DarkToggle();
        readonly DarkToggle mvfgInterface = new DarkToggle();
        readonly DarkComboBox driverCacheWarm = new DarkComboBox();
        readonly DarkToggle crashDump = new DarkToggle();
        readonly DarkToggle d3d12Dred = new DarkToggle();
        readonly DarkComboBox packCopies = new DarkComboBox();
        readonly DarkToggle ownedSlab = new DarkToggle();
        readonly DarkToggle hdrOutput = new DarkToggle();
        readonly DarkToggle sessionWatch = new DarkToggle();
        readonly DarkToggle residencyAliasPool = new DarkToggle();
        readonly DarkToggle pipelineFreezeGuard = new DarkToggle();
        string pipelineWaitMs = "8";
        string keepWorldLoad = "on";
        readonly DarkToggle audioLock = new DarkToggle();
        readonly DarkComboBox waitSpin = new DarkComboBox();
        readonly DarkComboBox dstorageStaging = new DarkComboBox();
        readonly DarkComboBox keptMips = new DarkComboBox();
        readonly DarkToggle hidePipelineBanner = new DarkToggle();
        readonly DarkComboBox recordPriorityLevel = new DarkComboBox();
        readonly DarkComboBox copyEnhancedBarrier = new DarkComboBox();
        readonly DarkComboBox amdFastFp = new DarkComboBox();
        readonly DarkComboBox nativeFp16 = new DarkComboBox();
        readonly DarkComboBox retireHoldHeaps = new DarkComboBox();
        readonly DarkComboBox dstoragePriority = new DarkComboBox();
        readonly DarkToggle subrenderTlsCache = new DarkToggle();
        readonly DarkToggle rtUpdateCache = new DarkToggle();
        readonly DarkToggle stagingGpuUpload = new DarkToggle();
        readonly DarkToggle subrenderOrder = new DarkToggle();
        readonly DarkToggle asyncGamesave = new DarkToggle();
        readonly DarkToggle warmCompute = new DarkToggle();
        readonly DarkToggle giReflectFix = new DarkToggle();
        readonly DarkToggle amdPlainBranches = new DarkToggle();
        readonly DarkComboBox dualsenseTriggers = new DarkComboBox();
        readonly DarkComboBox dualsenseTriggerStyle = new DarkComboBox();
        readonly DarkComboBox dualsenseBluetooth = new DarkComboBox();
        readonly DarkComboBox dualsenseHaptics = new DarkComboBox();
        readonly DarkComboBox dualsenseSpeaker = new DarkComboBox();
        readonly DarkComboBox dualsenseSpeakerDb = new DarkComboBox();
        readonly DarkComboBox dualsensePoliceRadio = new DarkComboBox();
        readonly DarkComboBox dualsenseLowpass = new DarkComboBox();
        readonly DarkComboBox dualsenseSpeedLimiter = new DarkComboBox();
        readonly DarkComboBox dualsenseTriggerL2 = new DarkComboBox();
        readonly DarkComboBox dualsenseTriggerR2 = new DarkComboBox();
        readonly DarkComboBox consolePreset = new DarkComboBox();
        readonly DarkToggle rainFix = new DarkToggle();
        readonly DarkToggle giDowngradeFix = new DarkToggle();
        readonly DarkToggle waterDisturberOrder = new DarkToggle();
        readonly DarkToggle heatHaze = new DarkToggle();
        readonly DarkComboBox optOcclusion = new DarkComboBox();
        readonly DarkToggle soundThreads = new DarkToggle();
        readonly DarkComboBox mipBias = new DarkComboBox();
        static readonly string[] RuntimeDialogKeys = { "auto_vrr", "fg_cap_low_latency", "external_pacing", "uav_clear", "background_quiet", "heap_not_zeroed", "lighting_diag", "jitter_diag", "fsr_disable_custom", "fg_car_fix", "fg_edge_fix", "texevents_soft_mb", "smh_opt", "rdna_opt", "place_values" };
        // Input, photo and texture options share INI/import handling outside the FSR dialog.
        static readonly string[] RuntimeKeys = RuntimeDialogKeys.Concat(new[] { "near_texture_protect", "pad_auto_switch", "ps_mute_menu", "photo_hdr_copy" }).ToArray();
        static readonly string[] FsrSafetyKeys = { "fg_car_fix", "fg_edge_fix", "fg_cap_low_latency", "auto_vrr" };
        readonly Dictionary<string,string> runtimeValues = new Dictionary<string,string>(StringComparer.OrdinalIgnoreCase);
        readonly DarkTextBox fsrCustomPathBox = new DarkTextBox("外置 FSR / 帧生成", "预检或恢复官方 FSR", "");
        TextBox fsrCustomPath { get { return fsrCustomPathBox.Inner; } }
        readonly DarkComboBox dlssPreset = new DarkComboBox();
        readonly DarkComboBox dlssBiasMask = new DarkComboBox();
        readonly DarkComboBox fgCameraMode = new DarkComboBox();
        readonly DarkComboBox mfgUnlocker = new DarkComboBox();
        readonly DarkComboBox fgBackend = new DarkComboBox();
        readonly DarkToggle neuralRendering = new DarkToggle();
        readonly DarkComboBox nrScale = new DarkComboBox();
        readonly DarkComboBox nrReuse = new DarkComboBox();
        readonly DarkToggle pagerDecommit = new DarkToggle();
        readonly DarkToggle texKeepHot = new DarkToggle();
        readonly DarkComboBox vramReserve = new DarkComboBox();
        readonly DarkComboBox cleanShadows = new DarkComboBox();
        readonly DarkComboBox frameLatency = new DarkComboBox();
        readonly DarkToggle earlyDepthRecover = new DarkToggle();
        readonly DarkToggle waveUniformOpt = new DarkToggle();
        readonly DarkComboBox titlePriorityMax = new DarkComboBox();
        readonly DarkToggle remapReadBackoff = new DarkToggle();
        readonly DarkToggle xmemRejectSmall2m = new DarkToggle();
        readonly DarkComboBox rdna3WireNoConservative = new DarkComboBox();
        readonly DarkComboBox rdna3LodCrossfade = new DarkComboBox();
        readonly DarkComboBox texBlockMb = new DarkComboBox();
        readonly DarkToggle sparseRetain = new DarkToggle();
        readonly DarkToggle asyncLog = new DarkToggle();
        readonly DarkToggle optGpuPools = new DarkToggle();
        readonly DarkToggle optRtReflections = new DarkToggle();
        readonly DarkToggle optRtLighting = new DarkToggle();
        readonly DarkToggle optRtShadows = new DarkToggle();
        readonly DarkToggle optSunAtlas = new DarkToggle();
        readonly DarkToggle cableAa = new DarkToggle();
        readonly DarkToggle keyPedals = new DarkToggle();
        readonly DarkToggle padAwake = new DarkToggle();
        readonly DarkToggle retailGuards = new DarkToggle();
        readonly DarkToggle noMods = new DarkToggle();
        readonly DarkComboBox padDisconnect = new DarkComboBox();
        static readonly string[] DisconnectModes = { "normal", "pause", "grace" };
        readonly DarkToggle rtCompactPrebuilt = new DarkToggle();
        readonly DarkComboBox aliasTiledAmd = new DarkComboBox();
        readonly DarkComboBox aliasOverlapLimit = new DarkComboBox();
        DarkButton undoPresetBtn;
        readonly DarkToggle lowSpecToggle = new DarkToggle();
        string lowSpecMode = "auto";
        const int LowSpecTab = 6;
        const int LowSpecHeight = 404;
        readonly DarkToggle nearTextureProtect = new DarkToggle();
        readonly DarkComboBox uploadLimit = new DarkComboBox();
        bool syncingLowSpec;
        readonly DarkToggle runExpert = new DarkToggle();
        readonly DarkToggle hardwareAutoAdapt = new DarkToggle();
        readonly DarkToggle pictureExpert = new DarkToggle();
        readonly DarkToggle advancedExpert = new DarkToggle();
        Panel hiddenOptionHost;
        HardwareProfile hardwareProfileOverride = null;
        bool startupHardwareChecked;
        string evaluatedHardwareFingerprint;
        string hardwareAdaptNotice = "";
        Func<string> formatHardwareNotice;
        string lastHardwareAdaptSummary = "";
        sealed class PresetSnapshot
        {
            public Dictionary<string, string> Settings;
            public Dictionary<string, string> Options;
            public HashSet<string> DirtySettingKeys;
            public HashSet<string> DirtyOptionKeys;
            public bool WasUnsaved;
            public HashSet<string> PictureKeys;
            public readonly HashSet<string> OptionKeys = new HashSet<string>();
            public bool ChangesMode;
            public int Mode;
        }
        PresetSnapshot lastPresetSnapshot;
        string detectedGpuName = "";
        DarkComboBox resolutionAspectFilter;
        bool filteringResolution;
        string automaticResolution = "default";
        string loadedDiskResolution = "default";
        DarkButton systemHealthBtn;
        readonly DarkToggle treeTrace = new DarkToggle();
        readonly DarkToggle treeHandoff = new DarkToggle();
        readonly DarkToggle gpuProgress = new DarkToggle();
        readonly DarkToggle streamTrace = new DarkToggle();
        readonly DarkComboBox precompileGuard = new DarkComboBox();
        readonly DarkComboBox treeLodScale = new DarkComboBox();
        readonly DarkTextBox treeRequestMarginBox = new DarkTextBox("树木请求余量", "auto", "m");
        readonly DarkComboBox dstorageBudget = new DarkComboBox();
        readonly DarkComboBox stagingPoolMb = new DarkComboBox();
        readonly DarkComboBox stagingThresholdMb = new DarkComboBox();
        TextBox treeRequestMargin { get { return treeRequestMarginBox.Inner; } }
        readonly DarkToggle minimizeOnLaunch = new DarkToggle();
        readonly DarkToggle intro = new DarkToggle();
        readonly DarkToggle preload = new DarkToggle();
        bool minimizedForGame;
        readonly Label heroSummaryTitle = new Label();
        readonly Label heroSummarySub = new Label();
        readonly Label tipAdvisoryLabel = new Label();
        readonly Label presetContext = new Label();
        readonly List<DarkButton> quickPresets = new List<DarkButton>();

        // Page 2: F10 · 画面预设与分组
        DarkScrollPanel pictureScrollPanel, toolsScrollPanel;
        CardPanel pictureStudioCard;
        readonly List<PresetCard> presetCards = new List<PresetCard>();
        readonly Label pipelinePreviewMain = new Label();
        readonly PillBadge pipelineLoadBadge = new PillBadge();
        readonly List<FilterChip> pictureSectionChips = new List<FilterChip>();
        readonly DarkToggle pictureModifiedOnly = new DarkToggle();
        readonly List<PictureGroupBlock> pictureGroups = new List<PictureGroupBlock>();
        readonly Dictionary<string, DarkComboBox> settingCombos = new Dictionary<string, DarkComboBox>(StringComparer.OrdinalIgnoreCase);
        readonly Dictionary<string, Label> settingLabels = new Dictionary<string, Label>(StringComparer.OrdinalIgnoreCase);
        readonly Dictionary<string, SettingDef> settingDefs = new Dictionary<string, SettingDef>(StringComparer.OrdinalIgnoreCase);
        readonly Dictionary<string, DarkButton> settingResetBtns = new Dictionary<string, DarkButton>(StringComparer.OrdinalIgnoreCase);
        Label pictureEmpty, controlsEmpty;
        string selectedPictureSection = "全部";

        // In-memory authoritative settings state (allows lazy tab creation with zero data loss)
        readonly Dictionary<string, string> settingsValues = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        readonly Dictionary<string, string> controlValues = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        readonly bool[] tabBuilt = new bool[4];
        string lastPhysMemText = "";
        string lastCommitMemText = "";
        string lastMemAdvText = "";
        string lastTipAdvText = "";

        // Page 2 (Tab 2): F10 · 进阶画质
        readonly DarkTextBox untestedSearchBox = new DarkTextBox("搜索进阶设置", "搜索名称或键名    Ctrl+F", "");
        TextBox untestedSearch { get { return untestedSearchBox.Inner; } }
        readonly List<FilterChip> untestedCatChips = new List<FilterChip>();
        readonly DarkToggle untestedModifiedOnly = new DarkToggle();
        readonly Label untestedVisibleLabel = new Label();
        UntestedListView untestedListView;
        Label advancedValueHeader;
        bool keepNativeTaa;
        string selectedUntestedCategory = "全部";

        // Page 3 (Tab 3): F10 · 控制
        readonly DarkComboBox ctrlProfile = new DarkComboBox();
        readonly DarkComboBox ctrlSensitivity = new DarkComboBox();
        readonly DarkComboBox ctrlInvertY = new DarkComboBox();
        readonly DarkComboBox ctrlWheelInvert = new DarkComboBox();
        readonly DarkComboBox ctrlAutoCenter = new DarkComboBox();
        readonly DarkComboBox ctrlKeyboardDriving = new DarkComboBox();
        readonly DarkComboBox ctrlAdsSensitivity = new DarkComboBox();
        readonly DarkComboBox ctrlLmbMelee = new DarkComboBox();
        readonly DarkComboBox ctrlFlightMouse = new DarkComboBox();
        readonly DarkTextBox ctrlSearchBox = new DarkTextBox("搜索键位", "搜索动作或按键    Ctrl+F", "");
        TextBox ctrlSearch { get { return ctrlSearchBox.Inner; } }
        readonly List<FilterChip> ctrlCategoryChips = new List<FilterChip>();
        readonly Label ctrlVisibleLabel = new Label();
        DarkScrollPanel ctrlScrollPanel;
        readonly List<ControlBindRow> ctrlBindRows = new List<ControlBindRow>();
        readonly Dictionary<string, TextBox> ctrlBindBoxes = new Dictionary<string, TextBox>(StringComparer.OrdinalIgnoreCase);
        readonly Label ctrlFileStatusLabel = new Label();
        string selectedCtrlCategory = "全部";
        bool controlsDirty;

        readonly HashSet<string> dirtySettingKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        readonly HashSet<string> dirtyOptionKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        Dictionary<string, string> loadedOptionValues;

        // Bottom bar
        readonly Label status = new Label();
        Panel statusDotPanel;
        Color statusDotColor = Theme.InkSecondary;
        readonly PillBadge unsavedBadge = new PillBadge();
        readonly DarkButton start;
        readonly DarkButton save;

        readonly Timer uiTickTimer = new Timer { Interval = 1000 };
        XElement state;
        Process runningProcess;
        DateTime? runStartedAt;
        bool stoppingGame;
        bool stopRequestedByUser;
        bool hasUnsavedChanges;
        int telemetryTickCounter;
        bool loading;
        bool syncingHdr;
        bool dependencyCheckInFlight;
        bool dependencyCheckStarted;
        bool dependencyDownloadInFlight;
        int detectedVramGb;
        bool isRadeon;
        int activeTabIndex = -1;
        ScrollWheelFilter wheelFilter;

        sealed class ScrollWheelFilter : IMessageFilter
        {
            const int WM_MOUSEWHEEL = 0x020A;
            readonly MainWindow owner;

            public ScrollWheelFilter(MainWindow form)
            {
                owner = form;
            }

            public bool PreFilterMessage(ref Message m)
            {
                if (m.Msg != WM_MOUSEWHEEL) return false;
                if (owner == null || owner.IsDisposed || !owner.Visible) return false;
                if (Form.ActiveForm != null && Form.ActiveForm != owner) return false;
                int delta = unchecked((short)((long)m.WParam >> 16));
                Point pt = new Point(unchecked((short)(long)m.LParam), unchecked((short)((long)m.LParam >> 16)));
                if (DarkPopupList.WheelInside(pt, delta)) return true;
                Control target = Control.FromChildHandle(m.HWnd);
                if (!DarkPopupList.IsAnyOpen && (target == null || target.FindForm() != owner)) return false;

                UntestedListView list = owner.untestedListView;
                if (list != null && list.Visible && list.RectangleToScreen(list.ClientRectangle).Contains(pt))
                {
                    list.HandleMouseWheel(delta);
                    return true;
                }
                foreach (DarkScrollPanel scroll in new[] { owner.sideScroll, owner.runScroll })
                    if (scroll.Visible && scroll.MaxScrollY > 0 && scroll.RectangleToScreen(scroll.ClientRectangle).Contains(pt))
                    {
                        scroll.HandleMouseWheel(delta);
                        return true;
                    }
                DarkScrollPanel tools = owner.toolsScrollPanel;
                DarkScrollPanel p = tools != null && !tools.IsDisposed && tools.Visible ? tools
                    : owner.activeTabIndex == 1 ? owner.pictureScrollPanel : owner.ctrlScrollPanel;
                if (p != null && !p.IsDisposed && p.Visible && p.IsHandleCreated && p.MaxScrollY > 0)
                {
                    if (p.RectangleToScreen(p.ClientRectangle).Contains(pt))
                    {
                        p.HandleMouseWheel(delta);
                        return true;
                    }
                }
                return false;
            }
        }

        sealed class PictureCellItem
        {
            public SettingDef Def;
            public Panel Container;
        }

        sealed class PictureGroupBlock
        {
            public string GroupKey;
            public string Title;
            public CardPanel Card;
            public Label CountLabel;
            public List<PictureCellItem> Cells = new List<PictureCellItem>();
        }

        sealed class ControlBindRow
        {
            public ControlBindDef Def;
            public string Category;
            public Panel RowPanel;
            public TextBox Box;
        }

        [STAThread]
        static void Main()
        {
            // VODKA b6eba2c: keep DLL search process-local to System32 so proxy winmm.dll/mod DLLs beside the launcher cannot hijack it.
            try { NativeMethods.SetDefaultDllDirectories(NativeMethods.LOAD_LIBRARY_SEARCH_SYSTEM32); } catch { }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);

            string normDir = Path.GetFullPath(LauncherDirectory).TrimEnd('\\').ToLowerInvariant();
            string dirHash;
            using (SHA256 sha = SHA256.Create())
            {
                byte[] bytes = sha.ComputeHash(Encoding.UTF8.GetBytes(normDir));
                var sb = new StringBuilder(16);
                for (int i = 0; i < 8; i++) sb.Append(bytes[i].ToString("x2", CultureInfo.InvariantCulture));
                dirHash = sb.ToString();
            }

            bool createdNew;
            using (var singleInstanceMutex = new System.Threading.Mutex(true, "Local\\CinderLauncher_" + dirHash, out createdNew))
            {
                if (!createdNew)
                {
                    bool broughtExisting = false;
                    try
                    {
                        using (Process cur = Process.GetCurrentProcess())
                        {
                            string curExe = Path.GetFullPath(typeof(MainWindow).Assembly.Location);
                            foreach (Process p in Process.GetProcessesByName(cur.ProcessName))
                            {
                                try
                                {
                                    if (p.Id == cur.Id) continue;
                                    string otherExe = Path.GetFullPath(p.MainModule.FileName);
                                    if (string.Equals(otherExe, curExe, StringComparison.OrdinalIgnoreCase) && p.MainWindowHandle != IntPtr.Zero)
                                    {
                                        if (NativeMethods.BringWindowToFront(p.MainWindowHandle))
                                        {
                                            broughtExisting = true;
                                            break;
                                        }
                                    }
                                }
                                catch { }
                                finally { p.Dispose(); }
                            }
                        }
                    }
                    catch { }

                    if (!broughtExisting)
                    {
                        try
                        {
                            string cfgPath = Path.Combine(LauncherDirectory, "launcher-settings.xml");
                            if (File.Exists(cfgPath))
                            {
                                var el = XElement.Load(cfgPath);
                                UiLang.SetEnglish(string.Equals((string)el.Attribute("ui_lang"), "en", StringComparison.OrdinalIgnoreCase));
                            }
                        }
                        catch { }
                        MessageBox.Show(
                            UiLang.T("Cinder 启动器已在运行中，请勿重复打开同一目录的启动器。", "Cinder Launcher is already running for this directory."),
                            UiLang.T("Cinder 启动器", "Cinder Launcher"),
                            MessageBoxButtons.OK,
                            MessageBoxIcon.Information);
                    }
                    return;
                }

                Application.Run(new MainWindow());
                GC.KeepAlive(singleInstanceMutex);
            }
        }

        // Coordinates in the builders are 96-DPI design pixels. Always reflow from
        // these edges, never from the result of a previous resize.
        readonly Dictionary<Control, Rectangle> design = new Dictionary<Control, Rectangle>();
        float uiScale = 1f;
        bool layoutReady, inReflow;
        Rectangle lastWorkArea;
        bool wasMaximized, wasMinimized;
        // Outer pixels, after WinForms DPI scaling. An empty preference means automatic.
        // Keep the applied size separate: a smaller monitor may only fit a temporary clamp.
        Size preferredWindowSize, appliedWindowSize;
        bool windowSizeChanged, savedMaximized;
        Panel sidebar, header, footer, sideDetails;
        DarkScrollPanel sideScroll, runScroll;
        CardPanel runCard, heroCard, tipCard;
        Panel[] runPanels;
        FilterChip[] runChips;
        Label navGroup;
        Control navRule;
        DarkButton recommendBtn, zipLogsBtn;

        int Px(int n) { return (int)Math.Round(n * uiScale); }

        static Size AdaptiveMinimum(Rectangle area, float scale)
        {
            return new Size(Math.Max(1, Math.Min(area.Width, (int)Math.Round(992 * scale))),
                Math.Max(1, Math.Min(area.Height, (int)Math.Round(560 * scale))));
        }

        internal static Rectangle ComputeAdaptiveWindowBounds(Rectangle area, float dpiScale, Size preferred)
        {
            Size minimum;
            return ComputeAdaptiveWindowBounds(area, dpiScale, preferred, out minimum);
        }

        static Rectangle ComputeAdaptiveWindowBounds(Rectangle area, float dpiScale, Size preferred, out Size minimum)
        {
            minimum = Size.Empty;
            if (area.Width < 1 || area.Height < 1) return Rectangle.Empty;
            double scale = dpiScale >= 0.5f && dpiScale <= 8f ? dpiScale : 1;
            int maxW = Math.Max(1, area.Width - 2 * (int)Math.Round(Math.Min(20 * scale, area.Width * .02)));
            int maxH = Math.Max(1, area.Height - 2 * (int)Math.Round(Math.Min(16 * scale, area.Height * .02)));
            minimum = AdaptiveMinimum(new Rectangle(0, 0, maxW, maxH), (float)scale);
            bool restore = preferred.Width > 0 && preferred.Height > 0;
            if (restore)
            {
                // The inset is for initial placement only. A manual size may fill the work area.
                maxW = area.Width;
                maxH = area.Height;
            }
            int width = restore ? preferred.Width : (int)Math.Round(1228 * scale + Math.Max(0, area.Width - 1280 * scale) * .38);
            int height = restore ? preferred.Height : (int)Math.Round(Math.Min(.96 * area.Height,
                768 * scale + Math.Max(0, area.Height - 800 * scale) * .40));
            width = Math.Min(maxW, Math.Max(minimum.Width, width));
            height = Math.Min(maxH, Math.Max(minimum.Height, height));
            return new Rectangle(area.Left + (area.Width - width) / 2, area.Top + (area.Height - height) / 2, width, height);
        }

        void RestoreWindow()
        {
            int w, h;
            bool max;
            int.TryParse((string)state.Attribute("window_width"), out w);
            int.TryParse((string)state.Attribute("window_height"), out h);
            bool.TryParse((string)state.Attribute("window_maximized"), out max);
            lastWorkArea = Screen.FromPoint(Cursor.Position).WorkingArea;
            preferredWindowSize = w > 0 && h > 0 ? new Size(w, h) : Size.Empty;
            Size minimum;
            Rectangle bounds = ComputeAdaptiveWindowBounds(lastWorkArea, uiScale, preferredWindowSize, out minimum);
            MinimumSize = minimum;
            Bounds = bounds;
            appliedWindowSize = Size;
            savedMaximized = wasMaximized = max;
            if (max) WindowState = FormWindowState.Maximized;
        }

        void CaptureWindowSize()
        {
            Size size = WindowState == FormWindowState.Normal ? Size : RestoreBounds.Size;
            if (!layoutReady || size.Width <= 0 || size.Height <= 0 || size == appliedWindowSize) return;
            preferredWindowSize = appliedWindowSize = size;
            windowSizeChanged = true;
        }

        void RememberWindow(XElement target)
        {
            if (!preferredWindowSize.IsEmpty)
            {
                target.SetAttributeValue("window_width", preferredWindowSize.Width);
                target.SetAttributeValue("window_height", preferredWindowSize.Height);
            }
            target.SetAttributeValue("window_maximized", wasMaximized);
        }

        void WriteLauncherState()
        {
            CaptureWindowSize();
            RememberWindow(state);
            WriteText(statePath, state.ToString() + Environment.NewLine);
            windowSizeChanged = false;
            savedMaximized = wasMaximized;
        }

        void SaveWindowOnClose()
        {
            CaptureWindowSize();
            if (!windowSizeChanged && savedMaximized == wasMaximized) return;
            // Merge into the latest file, never commit pending game settings on close.
            XDocument doc;
            try { doc = XDocument.Load(statePath, LoadOptions.PreserveWhitespace); }
            catch (FileNotFoundException) { doc = new XDocument(new XElement("launcher")); }
            RememberWindow(doc.Root);
            WriteText(statePath, doc.ToString(SaveOptions.DisableFormatting));
        }

        void CheckWorkArea(bool force)
        {
            if (!layoutReady || inReflow || WindowState == FormWindowState.Minimized) return;
            Rectangle area = Screen.FromControl(this).WorkingArea;
            bool changed = area != lastWorkArea;
            if (!force && !changed) return;
            lastWorkArea = area;
            Size minimum;
            Size before = Size;
            Size requested = changed && !preferredWindowSize.IsEmpty ? preferredWindowSize : before;
            Rectangle safe = ComputeAdaptiveWindowBounds(area, uiScale, requested, out minimum);
            MinimumSize = minimum;
            if (WindowState == FormWindowState.Normal)
            {
                if (Size != safe.Size || !area.Contains(Bounds)) Bounds = safe;
                if (changed || Size != before) appliedWindowSize = Size;
            }
            else if (WindowState == FormWindowState.Maximized)
                NativeMethods.RefreshMaximizedBounds(Handle);
        }

        void CaptureDesign(Control parent)
        {
            foreach (Control child in parent.Controls)
            {
                design[child] = child.Bounds;
                if (child is Panel && !(child is DarkTextBox) && child != hiddenOptionHost)
                    CaptureDesign(child);
            }
        }

        // Map adjacent horizontal edges with identical rounding. Height and type
        // size are controlled by DPI, independent of the width of the monitor.
        void FitRow(Control parent, int designWidth, int offset = 0, double spacing = 1)
        {
            double sx = (double)parent.ClientSize.Width / designWidth;
            foreach (Control child in parent.Controls)
            {
                Rectangle b = design[child];
                int x = (int)Math.Round(b.Left * sx);
                child.SetBounds(x, offset + (int)Math.Round(Px(b.Top) * spacing), Math.Max(0, (int)Math.Round(b.Right * sx) - x),
                    Math.Max(1, Px(b.Bottom) - Px(b.Top)));
            }
        }

        void ReflowWorkspace()
        {
            if (!layoutReady || inReflow || WindowState == FormWindowState.Minimized) return;
            inReflow = true;
            SuspendLayout();
            try
            {
                int w = Math.Min(ClientSize.Width, Px(1844));
                int h = ClientSize.Height;
                int x = (ClientSize.Width - w) / 2;
                bool compact = w < Px(1180);
                int side = compact ? 0 : Px(244);
                int top = compact ? Px(74) : 0;
                sidebar.SetBounds(x, 0, compact ? w : side, compact ? top : h);
                navGroup.Visible = navRule.Visible = sideScroll.Visible = !compact;
                for (int i = 0; i < navButtons.Length; i++)
                {
                    int navW = Math.Max(1, (w - Px(250)) / 4);
                    navButtons[i].SetBounds(compact ? Px(244) + i * navW : Px(12),
                        compact ? Px(14) : Px(114 + 52 * i), compact ? Math.Max(1, navW - Px(4)) : Px(220), Px(46));
                }
                sideScroll.SetBounds(0, Px(326), Px(244), Math.Max(1, h - Px(326)));
                sideScroll.ContentHeight = Px(402);
                Panel detailsParent = compact ? runScroll.ContentHost : sideScroll.ContentHost;
                if (sideDetails.Parent != detailsParent) sideDetails.Parent = detailsParent;
                if (!compact)
                {
                    sideDetails.SetBounds(0, 0, sideScroll.ContentHost.Width, Px(400));
                    FitRow(sideDetails, 244);
                    FitRow(runtimeDotPanel.Parent, 216);
                }
                int width = w - side;
                int bar = h < Px(720) || compact ? Px(64) : Px(76);
                int body = Math.Max(1, h - top - bar * 2);
                header.SetBounds(x + side, top, width, bar);
                footer.SetBounds(x + side, h - bar, width, bar);
                FitRow(header, 936, (bar - Px(74)) / 2);
                if (activeTabIndex == 0) headerTitle.Width = Math.Max(1, lowSpecToggle.Left - headerTitle.Left - Px(6));
                FitRow(footer, 936, (bar - Px(76)) / 2);
                for (int i = 0; i < tabPages.Length; i++)
                    tabPages[i].SetBounds(x + side, top + bar, width, body);
                if (activeTabIndex == 0) LayoutRunPage(width, body, compact);
                if (tabBuilt[1] && activeTabIndex == 1) LayoutPicturePage(width, body);
                if (tabBuilt[2] && activeTabIndex == 2) LayoutListPage(untestedListView, width, body);
                if (tabBuilt[3] && activeTabIndex == 3) LayoutListPage(ctrlScrollPanel, width, body);
            }
            finally
            {
                ResumeLayout(false);
                inReflow = false;
            }
        }

        void LayoutRunPage(int width, int height, bool compact)
        {
            int margin = Px(width < Px(1020) ? 10 : 20);
            int gap = Px(height < Px(580) ? 6 : 12);
            bool wrap = width - 2 * margin < Px(lowSpecToggle.Checked && runExpert.Checked ? 1040 : 936);
            int barH = Px(wrap ? 86 : 48);
            runCard.SetBounds(margin, gap, Math.Max(1, width - margin * 2), barH);
            int pad = Px(10);
            int right = runCard.Width - pad;
            int actionY = Px(wrap ? 47 : 9);
            int stretch = Math.Max(0, (right - Px(914)) / 10);
            foreach (Control action in new Control[] { zipLogsBtn, recommendBtn, hardwareAutoAdapt, runExpert })
            {
                int actionWidth = Px(action == zipLogsBtn ? 100 : action == recommendBtn ? 104 :
                    action == hardwareAutoAdapt ? 122 : 110) + stretch;
                action.SetBounds(right - actionWidth, actionY, actionWidth, Px(30));
                right = action.Left - Px(6);
            }
            int slots = lowSpecToggle.Checked && runExpert.Checked ? runChips.Length : LowSpecTab;
            int chipPitch = Math.Max(1, ((wrap ? runCard.Width - pad : right) - pad) / slots);
            for (int i = 0; i < runChips.Length; i++)
            {
                int slot = i == LowSpecTab && !runExpert.Checked ? 2 : i;
                runChips[i].SetBounds(pad + slot * chipPitch, Px(9), Math.Max(1, chipPitch - Px(3)), Px(30));
            }
            int y = runCard.Bottom + gap;
            runScroll.SetBounds(0, y, width, Math.Max(1, height - y));
            int active = Array.FindIndex(runChips, chip => chip.Selected);
            int panelHeight = active == LowSpecTab ? Px(LowSpecHeight) : active == 5 ? toolsScrollPanel.ContentHeight :
                Px(active == 0 && !runExpert.Checked ? 186 : 250);
            int tipWidth = Math.Max(1, width - 2 * margin - Px(110));
            int tipHeight = Math.Max(Px(20), TextRenderer.MeasureText(tipAdvisoryLabel.Text, tipAdvisoryLabel.Font,
                new Size(tipWidth, int.MaxValue), TextFormatFlags.WordBreak | TextFormatFlags.NoPrefix).Height);
            int staticHeight = Px(80) + Px(84) + Px(36) + tipHeight;
            int spare = Math.Max(0, runScroll.Height - staticHeight - panelHeight - 4 * gap);
            double spacing = compact || active == 5 || active == LowSpecTab ? 1 : 1 + Math.Min(.35, spare * .6 / panelHeight);
            if (!compact) gap += Math.Min(Px(14), spare / 10);
            panelHeight = (int)Math.Round(panelHeight * spacing);
            int used = staticHeight + panelHeight + 4 * gap;
            if (compact) used += Px(266) + gap;
            runScroll.ContentHeight = used;
            int cardW = Math.Max(1, runScroll.ContentHost.Width - 2 * margin);
            y = 0;
            heroCard.SetBounds(margin, y, cardW, Px(80));
            FitRow(heroCard, 888);
            y = heroCard.Bottom + gap;
            dirCardPanel.SetBounds(margin, y, cardW, Px(84));
            FitRow(dirCardPanel, 888);
            y = dirCardPanel.Bottom + gap;
            for (int i = 0; i < runPanels.Length; i++)
            {
                Panel panel = runPanels[i];
                panel.SetBounds(margin, y, cardW, i == active ? panelHeight : Px(i == LowSpecTab ? LowSpecHeight : 250));
                if (i != 5) FitRow(panel, 872, 0, i == active ? spacing : 1);
            }
            if (!runExpert.Checked)
                foreach (Control c in new Control[] { minimizeOnLaunch, intro, hidePipelineBanner }) c.Top = (int)Math.Round(Px(155) * (active == 0 ? spacing : 1));
            toolsScrollPanel.Bounds = runPanels[5].ClientRectangle;
            FitRow(toolsScrollPanel.ContentHost, 872);
            y += panelHeight + gap;
            tipCard.SetBounds(margin, y, cardW, Px(36) + tipHeight);
            FitRow(tipCard, 888);
            tipAdvisoryLabel.Height = tipHeight;
            if (compact)
            {
                sideDetails.SetBounds(margin, tipCard.Bottom + gap, cardW, Px(266));
                Control telemetry = runtimeDotPanel.Parent;
                telemetry.SetBounds(0, 0, cardW / 2, Px(254));
                FitRow(telemetry, 216);
                int linkY = Px(38);
                foreach (Control link in sideDetails.Controls)
                    if (link != telemetry)
                    {
                        link.SetBounds(cardW / 2 + gap, linkY, cardW / 2 - gap, Px(38));
                        linkY += Px(44);
                    }
            }
        }

        void LayoutPicturePage(int width, int height)
        {
            int inset = Px(14);
            int cardW = Math.Max(1, width - inset * 2 - Px(30));
            Control filters = pictureExpert.Parent;
            filters.SetBounds(inset, Px(7), cardW, Px(34));
            FitRow(filters, 868);
            pictureScrollPanel.SetBounds(0, Px(48), width, Math.Max(1, height - Px(48)));
            pictureStudioCard.SetBounds(inset, Px(4), cardW, Px(222));
            FitRow(pictureStudioCard, 868);
            FitRow(pipelinePreviewMain.Parent, 828);
            pictureEmpty.Width = cardW;
            ReflowPictureGroups();
        }

        void LayoutListPage(Control list, int width, int height)
        {
            Control card = list.Parent;
            Control first = card.Parent.Controls.Cast<Control>().First(c => c != card);
            int margin = Px(12);
            int cardW = Math.Max(1, width - margin * 2);
            first.SetBounds(margin, margin, cardW, Px(design[first].Height));
            FitRow(first, 888);
            int y = first.Bottom + margin;
            card.SetBounds(margin, y, cardW, Math.Max(1, height - y - margin));
            Control bar = card.Controls.Cast<Control>().First(c => c != list);
            int edge = Px(1);
            bar.SetBounds(edge, edge, Math.Max(1, card.Width - 2 * edge), Px(design[bar].Height));
            FitRow(bar, 886);
            list.SetBounds(edge, bar.Bottom, bar.Width, Math.Max(1, card.Height - bar.Bottom - edge));
            if (list == ctrlScrollPanel)
            {
                foreach (var row in ctrlBindRows)
                {
                    row.RowPanel.Width = Math.Max(1, ctrlScrollPanel.Width - Px(42));
                    FitRow(row.RowPanel, 854);
                }
            }
        }

        MainWindow()
        {
            settingsIniPath = ResolveSettingsIniPath();
            string initialPath = settingsIniPath;
            var firstRead = Task.Factory.StartNew(() => ReadSettingsIni(initialPath));
            string stateError = "";
            try { state = File.Exists(statePath) ? XElement.Load(statePath) : new XElement("launcher"); }
            catch (Exception error) { state = new XElement("launcher"); stateError = error.Message; }
            UiLang.SetEnglish(string.Equals(GetRememberedValue("ui_lang"), "en", StringComparison.OrdinalIgnoreCase));

            Font = new Font("Microsoft YaHei UI", 9.5F);
            fontTitle = new Font(Font.FontFamily, 13.5F, FontStyle.Bold);
            fontHeading = new Font(Font.FontFamily, 10.5F, FontStyle.Bold);
            fontBold = new Font(Font.FontFamily, 9.2F, FontStyle.Bold);
            fontSmall = new Font(Font.FontFamily, 8.4F, FontStyle.Regular);
            fontMicro = new Font(Font.FontFamily, 7.8F, FontStyle.Bold);

            appIcon = LoadEmbeddedAppIcon(Math.Max(32, SystemInformation.IconSize.Width), true);
            appSmallIcon = LoadEmbeddedAppIcon(Math.Max(16, SystemInformation.SmallIconSize.Width), false);
            appEmblemBitmap = LoadEmbeddedEmblemBitmap(appIcon);

            SuspendLayout();

            Text = UiLang.T("Cinder 启动器", "Cinder Launcher") + " v1.0.8";
            if (appIcon != null) Icon = appIcon;
            FormBorderStyle = FormBorderStyle.Sizable;
            MaximizeBox = MinimizeBox = true;
            SizeGripStyle = SizeGripStyle.Auto;
            StartPosition = FormStartPosition.Manual;
            using (Graphics g = Graphics.FromHwnd(IntPtr.Zero)) uiScale = g.DpiX / 96f;
            BackColor = Theme.BgCanvas;
            ForeColor = Theme.InkPrimary;
            AllowDrop = true;
            DoubleBuffered = true;

            BuildSidebar();
            BuildTopHeader();
            BuildWorkspacePages();
            start = new DarkButton();
            save = new DarkButton();
            BuildBottomBar();
            BindDarkTextBox(gameBox, "游戏目录", "拖入或选择包含 game_scarlett_master.exe 的文件夹…");
            BindDarkTextBox(budgetBox, "流式预算，单位 MB", "default");
            BindDarkTextBox(cardBudgetBox, "显存上限，单位 MB", "default");
            BindDarkTextBox(untestedSearchBox, "搜索进阶设置", "搜索名称或键名    Ctrl+F");
            BindDarkTextBox(ctrlSearchBox, "搜索键位", "搜索动作或按键    Ctrl+F");

            CaptureDesign(this);
            AutoScaleDimensions = new SizeF(96F, 96F);
            AutoScaleMode = AutoScaleMode.Dpi;
            ResumeLayout(false);
            PerformLayout();

            RestoreWindow();
            AcceptButton = start;

            DragEventHandler dragEnter = delegate(object sender, DragEventArgs e)
            {
                if (e.Data.GetDataPresent(DataFormats.FileDrop))
                {
                    e.Effect = DragDropEffects.Copy;
                    SetDragHighlight(true);
                }
            };
            EventHandler dragLeave = delegate { SetDragHighlight(false); };
            DragEventHandler dragDrop = delegate(object sender, DragEventArgs e)
            {
                SetDragHighlight(false);
                var paths = e.Data.GetData(DataFormats.FileDrop) as string[];
                if (paths != null && paths.Length == 1) RunAction(() => RememberFolder(paths[0]));
            };
            DragEnter += dragEnter;
            DragLeave += dragLeave;
            DragDrop += dragDrop;

            uiTickTimer.Tick += delegate { OnUiTick(); };
            uiTickTimer.Start();

            wheelFilter = new ScrollWheelFilter(this);
            Application.AddMessageFilter(wheelFilter);

            layoutReady = true;
            SwitchTab(0);
            RunAction(() => LoadSettingsFrom(firstRead.Result));
            RefreshHardwareTelemetry();
            if (stateError.Length > 0) ShowStatus(UiLang.T("读取启动器设置失败：", "Failed to read launcher settings: ") + stateError, Theme.WarnText);
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == NativeMethods.WM_WINDOWPOSCHANGING && m.LParam != IntPtr.Zero)
            {
                try
                {
                    var wp = (NativeMethods.WINDOWPOS)Marshal.PtrToStructure(m.LParam, typeof(NativeMethods.WINDOWPOS));
                    if (NativeMethods.ClampMaximizedWindowPos(Handle, ref wp))
                        Marshal.StructureToPtr(wp, m.LParam, false);
                }
                catch { }
            }
            base.WndProc(ref m);
            if (m.Msg == NativeMethods.WM_SETTINGCHANGE || m.Msg == NativeMethods.WM_DISPLAYCHANGE)
                CheckWorkArea(true);
            if (m.Msg == NativeMethods.WM_DISPLAYCHANGE && !loading && IsHandleCreated && !Disposing)
                RefreshAutomaticResolution();
        }

        void RegisterLang(Action updater)
        {
            if (updater == null) return;
            updater();
            langUpdaters.Add(updater);
        }

        void BindText(Control c, string zh)
        {
            if (c == null) return;
            RegisterLang(delegate { c.Text = UiLang.Tr(zh); });
        }

        void BindTip(Control c, string zh)
        {
            if (c == null) return;
            RegisterLang(delegate { hints.SetToolTip(c, UiLang.Tr(zh)); });
        }

        void BindTip(Control c, string zh, string en)
        {
            if (c == null) return;
            RegisterLang(delegate { hints.SetToolTip(c, UiLang.T(zh, en)); });
        }

        void BindTip(Control c, Func<string> provider)
        {
            if (c == null || provider == null) return;
            RegisterLang(delegate { hints.SetToolTip(c, provider()); });
        }

        void BindDarkTextBox(DarkTextBox box, string accZh, string placeholderZh)
        {
            if (box == null) return;
            RegisterLang(delegate
            {
                box.Inner.AccessibleName = UiLang.Tr(accZh);
                box.Inner.Placeholder = UiLang.Tr(placeholderZh);
                box.Inner.Invalidate();
            });
        }

        void ToggleUiLanguage()
        {
            SwitchUiLanguage(!UiLang.IsEnglish, true);
        }

        void SwitchUiLanguage(bool english, bool persist)
        {
            DarkPopupList.CloseIfOpen();
            UiLang.SetEnglish(english);
            if (persist)
            {
                try
                {
                    state.SetAttributeValue("ui_lang", english ? "en" : "zh");
                    WriteLauncherState();
                }
                catch { }
            }
            RefreshUiLanguage();
            ShowStatus(UiLang.T("已切换为简体中文界面。", "Switched launcher interface to English."), Theme.Accent);
        }

        void RefreshUiLanguage()
        {
            bool batch = Visible && IsHandleCreated;
            if (batch) NativeMethods.SetRedraw(this, false);
            try
            {
                Text = UiLang.T("Cinder 启动器", "Cinder Launcher") + " v1.0.8";
                if (langToggleBtn != null)
                {
                    langToggleBtn.Text = UiLang.IsEnglish ? "ZH" : "EN";
                    hints.SetToolTip(langToggleBtn, UiLang.IsEnglish
                        ? "Switch interface to Simplified Chinese"
                        : "切换为英文界面 (Switch interface to English)");
                    langToggleBtn.Invalidate();
                }
                unsavedBadge.Text = UiLang.T("未保存", "Unsaved");
                unsavedBadge.Invalidate();
                save.Text = UiLang.T("保存设置", "Save Settings");
                save.Invalidate();

                for (int i = 0; i < langUpdaters.Count; i++)
                    langUpdaters[i]();

                for (int i = 0; i < allCombos.Count; i++)
                    allCombos[i].Invalidate();

                ShowPage(activeTabIndex);
                if (formatHardwareNotice != null) hardwareAdaptNotice = formatHardwareNotice();
                lastPhysMemText = "";
                lastCommitMemText = "";
                lastMemAdvText = "";
                lastTipAdvText = "";
                RefreshHardwareTelemetry();
                UpdateButtons();
                UpdateGameDirBadge();
                UpdateSummaryBadges();
                UpdateModifiedCounters();
                UpdateLivePipelinePreview();
                UpdateControlsFileStatusLabel();

                if (tabBuilt[1])
                {
                    for (int i = 0; i < presetCards.Count; i++)
                        ConfigurePresetCard(presetCards[i]);
                    ReflowPictureGroups();
                }
                if (tabBuilt[2])
                {
                    ApplyUntestedFilter(true);
                    if (untestedListView != null) untestedListView.Invalidate();
                }
                if (tabBuilt[3])
                {
                    ApplyControlsFilter();
                }
            }
            finally
            {
                if (batch)
                {
                    NativeMethods.SetRedraw(this, true);
                    Invalidate(true);
                }
            }
        }

        void SetDragHighlight(bool active)
        {
            if (dirCardPanel == null) return;
            dirCardPanel.BorderColor = active ? Theme.Accent : Theme.BorderSubtle;
            dirCardPanel.Invalidate();
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            NativeMethods.ApplyDarkTitleBar(Handle);
            NativeMethods.ApplyWindowIcons(Handle, appSmallIcon, appIcon);
        }

        protected override void OnSizeChanged(EventArgs e)
        {
            base.OnSizeChanged(e);
            if (WindowState == FormWindowState.Minimized)
            {
                wasMinimized = true;
                DarkPopupList.CloseIfOpen();
            }
            else
            {
                bool restoring = wasMinimized || (wasMaximized && WindowState == FormWindowState.Normal);
                wasMinimized = false;
                wasMaximized = WindowState == FormWindowState.Maximized;
                if (restoring) CheckWorkArea(true);
                ReflowWorkspace();
                DarkPopupList.FollowAnchor();
            }
            if (minimizedForGame && WindowState != FormWindowState.Minimized)
                minimizedForGame = false;
        }

        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            if (runningProcess != null && !stoppingGame && e.CloseReason == CloseReason.UserClosing)
            {
                DialogResult choice = MessageBox.Show(
                    this,
                    UiLang.Tr("游戏当前仍在运行。\n\n• 点击「是」：先尝试正常关闭游戏（最多等待 10 秒完成挂起与异步存档落盘；超时后强制结束可能丢失最后一次未落盘进度）并退出启动器\n• 点击「否」：仅关闭启动器，让游戏继续运行\n• 点击「取消」：返回启动器"),
                    UiLang.Tr("确认退出"),
                    MessageBoxButtons.YesNoCancel,
                    MessageBoxIcon.Question);
                if (choice == DialogResult.Cancel)
                {
                    e.Cancel = true;
                    return;
                }
                if (choice == DialogResult.Yes)
                    GameSession.Stop(runningProcess);
            }
            base.OnFormClosing(e);
            if (!e.Cancel) RunAction(SaveWindowOnClose);
        }

        protected override void OnResizeEnd(EventArgs e)
        {
            base.OnResizeEnd(e);
            CaptureWindowSize();
            CheckWorkArea(false);
        }

        void BuildSidebar()
        {
            sidebar = new DoubleBufferedPanel
            {
                BackColor = Theme.BgSidebar,
                Bounds = new Rectangle(0, 0, 244, 750),
                TabStop = false
            };
            sidebar.Paint += delegate(object sender, PaintEventArgs e)
            {
                Theme.DrawTopAccentStrip(e.Graphics, sidebar.Width, 3);
                using (var border = new Pen(Theme.BorderSubtle, 1f))
                    e.Graphics.DrawLine(border, sidebar.Width - 1, 0, sidebar.Width - 1, sidebar.Height);
            };
            Controls.Add(sidebar);

            var emblem = new DoubleBufferedPanel
            {
                BackColor = Theme.BgSidebar,
                Bounds = new Rectangle(18, 22, 42, 42),
                TabStop = false
            };
            emblem.Paint += delegate(object sender, PaintEventArgs e)
            {
                Graphics g = e.Graphics;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                using (var clear = new SolidBrush(Theme.BgSidebar))
                    g.FillRectangle(clear, emblem.ClientRectangle);
                if (appEmblemBitmap != null)
                {
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                    g.CompositingQuality = CompositingQuality.HighQuality;
                    g.DrawImage(appEmblemBitmap, new Rectangle(0, 0, emblem.Width, emblem.Height));
                    return;
                }
                DrawFallbackEmblem(g, emblem.ClientRectangle);
            };
            sidebar.Controls.Add(emblem);

            Label brandTitle = LabelAt(sidebar, "Cinder 启动器", 70, 20, 158, 24, Theme.InkPrimary);
            brandTitle.Font = fontTitle;
            hints.SetToolTip(brandTitle, CinderRoot);

            StartupHardware info = hardware.Result;
            verBadge = new PillBadge();
            ConfigureBadge(sidebar, verBadge, 70, 46, 114, 20, Theme.BgSurface, Theme.Accent, Theme.BorderSubtle);
            RegisterLang(delegate
            {
                string vh;
                string v = HardwareInfo.ReadRuntimeVersion(CinderRoot, out vh);
                verBadge.Text = v;
                verBadge.AccessibleName = v;
                verBadge.AccessibleDescription = vh;
                hints.SetToolTip(verBadge, vh);
                verBadge.Invalidate();
            });

            langToggleBtn = new DarkButton
            {
                Text = UiLang.IsEnglish ? "ZH" : "EN",
                Tone = ButtonTone.Secondary,
                Glyph = ButtonGlyph.None,
                Font = fontMicro,
                CornerRadius = 6
            };
            langToggleBtn.SetBounds(188, 45, 44, 22);
            hints.SetToolTip(langToggleBtn, UiLang.IsEnglish
                ? "Switch interface to Simplified Chinese"
                : "切换为英文界面 (Switch interface to English)");
            langToggleBtn.Click += delegate { RunAction(ToggleUiLanguage); };
            sidebar.Controls.Add(langToggleBtn);

            AddDivider(sidebar, 16, 80, 212);
            navRule = sidebar.Controls[sidebar.Controls.Count - 1];
            navGroup = LabelAt(sidebar, "工作区", 18, 90, 200, 18, Theme.InkMuted);
            navGroup.Font = fontMicro;

            string[] navNames = { "启动与运行", "F10 · 画面预设", "F10 · 进阶画质", "F10 · 控制键位" };
            int[] navIcons = { 0, 1, 3, 2 };
            int y = 114;
            for (int i = 0; i < 4; i++)
            {
                int index = i;
                string navZh = navNames[i];
                var nav = new NavItemButton
                {
                    Text = UiLang.Tr(navZh),
                    IconKind = navIcons[i],
                    Font = fontBold,
                    Bounds = new Rectangle(12, y, 220, 46)
                };
                BindText(nav, navZh);
                nav.Click += delegate { SwitchTab(index); };
                sidebar.Controls.Add(nav);
                navButtons[i] = nav;
                y += 52;
            }

            sideScroll = new DarkScrollPanel(244) { BackColor = Theme.BgSidebar };
            sidebar.Controls.Add(sideScroll);
            sideDetails = new DoubleBufferedPanel { BackColor = Theme.BgSidebar, Size = new Size(244, 400) };
            sideScroll.ContentHost.Controls.Add(sideDetails);
            // Live hardware & memory telemetry card
            var envCard = new CardPanel
            {
                OuterBackColor = Theme.BgSidebar,
                BackColor = Theme.BgSurface,
                FillColor = Theme.BgSurface,
                GradientBottomColor = Color.FromArgb(16, 22, 34),
                BorderColor = Theme.BorderSubtle,
                CornerRadius = 10,
                Bounds = new Rectangle(14, 14, 216, 254)
            };
            sideDetails.Controls.Add(envCard);

            Label envHead = LabelAt(envCard, "本机状态", 14, 11, 188, 18, Theme.InkMuted);
            envHead.Font = fontMicro;

            runtimeDotPanel = new DoubleBufferedPanel
            {
                BackColor = Theme.BgSurface,
                Bounds = new Rectangle(14, 37, 12, 12),
                TabStop = false
            };
            runtimeDotPanel.Paint += delegate(object sender, PaintEventArgs e)
            {
                Theme.PaintParentBackground(runtimeDotPanel, e.Graphics);
                e.Graphics.SmoothingMode = SmoothingMode.AntiAlias;
                int sz = Math.Max(7, Math.Min(runtimeDotPanel.Width, runtimeDotPanel.Height) - 4);
                int ox = (runtimeDotPanel.Width - sz) / 2;
                int oy = (runtimeDotPanel.Height - sz) / 2;
                using (var brush = new SolidBrush(runtimeDotColor))
                    e.Graphics.FillEllipse(brush, ox, oy, sz, sz);
            };
            envCard.Controls.Add(runtimeDotPanel);

            PlaceLabel(envCard, runtimeStatusLabel, UiLang.Tr("检查中…"), 30, 32, 172, 22, Theme.InkPrimary);
            runtimeStatusLabel.Font = fontBold;
            runtimeStatusLabel.AutoEllipsis = true;

            string gpuFull = info.Gpu;
            isRadeon = (gpuFull ?? "").IndexOf("Radeon", StringComparison.OrdinalIgnoreCase) >= 0;
            int vramGb = detectedVramGb = info.Vram;
            detectedGpuName = info.Gpu ?? "";
            string cpuFull = info.Cpu;
            int cpuThreads = info.Threads;
            string cpuShort = HardwareInfo.ShortenCpuName(cpuFull);
            HardwareProfile hwProf = info.Profile;

            Label gpuSpec = new Label();
            PlaceLabel(envCard, gpuSpec, "", 14, 58, 188, 18, Theme.InkSecondary);
            gpuSpec.Font = fontSmall;
            gpuSpec.AutoEllipsis = true;

            Label cpuSpec = new Label();
            PlaceLabel(envCard, cpuSpec, "", 14, 78, 188, 18, Theme.InkSecondary);
            cpuSpec.Font = fontSmall;
            cpuSpec.AutoEllipsis = true;

            RegisterLang(delegate
            {
                string gpuShort = HardwareInfo.ShortenGpuName(gpuFull);
                string archTag = (hwProf != null && hwProf.IsAmdGpu && hwProf.GpuArch.StartsWith("RDNA", StringComparison.Ordinal))
                    ? (" " + hwProf.GpuArch) : "";
                gpuSpec.Text = vramGb > 0
                    ? (UiLang.T("显卡：", "GPU: ") + gpuShort + " · " + vramGb + " GB" + archTag)
                    : (UiLang.T("显卡：", "GPU: ") + gpuShort);
                string topo = hwProf != null ? hwProf.CpuTopologyShort : (cpuThreads + "T");
                cpuSpec.Text = UiLang.T("CPU：", "CPU: ") + cpuShort + " (" + topo + ")";
                string dispLine = (hwProf != null && hwProf.DisplayWidth > 0 && hwProf.DisplayHeight > 0)
                    ? (Environment.NewLine + UiLang.Format("主显示器：{0}×{1} ({2})", "Primary Display: {0}x{1} ({2})",
                        hwProf.DisplayWidth, hwProf.DisplayHeight, hwProf.DisplayTierLabel))
                    : "";
                string fpLine = hwProf != null
                    ? (Environment.NewLine + UiLang.T("硬件指纹：", "HW Fingerprint: ") + hwProf.Fingerprint)
                    : "";
                string envTip = (string.IsNullOrEmpty(gpuFull) ? UiLang.T("显卡：未知", "GPU: Unknown") : UiLang.T("显卡：", "GPU: ") + gpuFull)
                    + (vramGb > 0 ? (" (" + vramGb + " GB" + archTag + ")") : "")
                    + Environment.NewLine
                    + (string.IsNullOrEmpty(cpuFull)
                        ? UiLang.Format("CPU：{0}", "CPU: {0}", topo)
                        : UiLang.Format("CPU：{0} ({1})", "CPU: {0} ({1})", cpuFull, topo))
                    + dispLine + fpLine
                    + Environment.NewLine + CinderRoot;
                hints.SetToolTip(envCard, envTip);
                hints.SetToolTip(runtimeStatusLabel, envTip);
                hints.SetToolTip(gpuSpec, envTip);
                hints.SetToolTip(cpuSpec, envTip);
            });

            AddDivider(envCard, 14, 104, 188);

            PlaceLabel(envCard, physMemLabel, UiLang.Tr("物理内存：读取中…"), 14, 112, 188, 18, Theme.InkSecondary);
            physMemLabel.Font = fontSmall;
            physMemLabel.AutoEllipsis = true;
            physMemBar.Bounds = new Rectangle(14, 134, 188, 8);
            envCard.Controls.Add(physMemBar);

            PlaceLabel(envCard, commitMemLabel, UiLang.Tr("提交内存：读取中…"), 14, 152, 188, 18, Theme.InkSecondary);
            commitMemLabel.Font = fontSmall;
            commitMemLabel.AutoEllipsis = true;
            commitMemBar.Bounds = new Rectangle(14, 174, 188, 8);
            envCard.Controls.Add(commitMemBar);

            PlaceLabel(envCard, memAdvisoryBadge, UiLang.Tr("内存状态：读取中…"), 14, 192, 188, 48, Theme.InkMuted);
            memAdvisoryBadge.Font = fontSmall;
            memAdvisoryBadge.TextAlign = ContentAlignment.TopLeft;
            RegisterLang(delegate
            {
                string commitTip = UiLang.T(
                    "提交上限取决于可用的物理内存容量和已分配的分页文件。这里显示当前提交余量，未计入分页文件可扩展的空间。" + Environment.NewLine
                    + "play.log 的 process commit 是进程私有提交量，system commit 是系统总提交量。不能用提交量减去物理常驻量推算分页文件或显存占用。",
                    "Commit limit depends on physical RAM plus allocated page file. Headroom shown here excludes potential pagefile growth." + Environment.NewLine
                    + "In play.log, process commit is private process commit and system commit is total system commit. Do not subtract resident RAM from commit to estimate pagefile or VRAM.");
                hints.SetToolTip(commitMemLabel, commitTip);
                hints.SetToolTip(memAdvisoryBadge, commitTip);
            });

            // Quick folder links
            var backup = ButtonAt(sideDetails, "备份本地存档", 14, 272, 216, 28, ButtonTone.Ghost, ButtonGlyph.Folder, BackupLocalSaves, true);
            BindTip(backup, "游戏退出后，校验并备份本启动器 data 下的 saves 和 storage。自定义数据目录不在范围内。", "After play, verify and copy saves and storage under this launcher's data folder. Excludes custom data paths.");
            ButtonAt(sideDetails, "打开运行目录", 14, 302, 216, 28, ButtonTone.Ghost, ButtonGlyph.Folder, () => OpenFolder(CinderRoot), true);
            ButtonAt(sideDetails, "打开日志目录", 14, 332, 216, 28, ButtonTone.Ghost, ButtonGlyph.Folder, () => OpenFolder(Path.Combine(CinderRoot, "logs")), true);
            ButtonAt(sideDetails, "打开设置目录", 14, 362, 216, 28, ButtonTone.Ghost, ButtonGlyph.Folder, () => OpenFolder(Path.GetDirectoryName(EnsureSettingsIniPath())), true);
        }

        void BuildTopHeader()
        {
            header = new DoubleBufferedPanel
            {
                BackColor = Theme.BgCanvas,
                Bounds = new Rectangle(244, 0, 936, 74),
                TabStop = false
            };
            header.Paint += delegate(object sender, PaintEventArgs e)
            {
                Theme.DrawTopAccentStrip(e.Graphics, header.Width, 3);
                using (var border = new Pen(Theme.BorderSubtle, 1f))
                    e.Graphics.DrawLine(border, 0, header.Height - 1, header.Width, header.Height - 1);
            };
            Controls.Add(header);

            PlaceLabel(header, headerTitle, "", 24, 14, 468, 26, Theme.InkPrimary);
            headerTitle.Font = fontTitle;
            PlaceLabel(header, headerSubtitle, "", 24, 42, 468, 20, Theme.InkSecondary);
            headerSubtitle.Font = fontSmall;

            CheckAt(header, lowSpecToggle, "低配模式", 180, 10, 126);
            CheckAt(header, diagnoseGpu, "GPU 崩溃诊断", 316, 10, 178);
            lowSpecToggle.Font = diagnoseGpu.Font = fontSmall;
            BindTip(lowSpecToggle, "按硬件自动显示低配优化。手动开关随设置保存，低配页可恢复自动识别。",
                "Show Low-Spec based on hardware. Save to keep a manual choice. Reset to automatic on the Low-Spec tab.");
            BindTip(diagnoseGpu, "仅排查掉驱或闪退时开启。下一局启用 DRED、崩溃转储、GPU 进度与网格检查，可能降低帧率。关闭无额外开销，不影响预热缓存。复现后点击打包日志。",
                "For driver resets or crashes only. Next game enables DRED, crash dumps, GPU progress and mesh checks. May reduce FPS. No extra cost when off. Warm caches are preserved. Use Zip Logs after reproducing.");
            diagnoseGpu.CheckedChanged += delegate
            {
                if (!loading) ShowStatus(diagnoseGpu.Checked
                    ? UiLang.T("下一局启用 DRED 与崩溃转储。复现后请打包日志。", "DRED and crash dumps enabled for the next game. Zip logs after reproducing.")
                    : UiLang.T("单次 GPU 崩溃诊断已关闭。", "One-time GPU diagnostics off."), Theme.InkSecondary);
            };

            systemHealthBtn = ButtonAt(header, "系统体检", 500, 21, 104, 32, ButtonTone.Secondary, ButtonGlyph.None, ShowSystemHealthDialog, false);
            BindTip(systemHealthBtn, "检查 VBS/HVCI、电源计划、分页文件、ReBAR、RTSS 冲突、8 个外置 DLL 与着色器替换包版本。");

            ConfigureBadge(header, runSummaryBadge, 612, 24, 188, 26, Theme.BgSurfaceAlt, Theme.InkSecondary, Theme.BorderSubtle);
            openLogHeaderBtn = ButtonAt(header, "查看日志", 810, 21, 102, 32, ButtonTone.Secondary, ButtonGlyph.Log, () => RunAction(OpenLatestPlayLog), false);

            ConfigureBadge(header, pictureModifiedBadge, 616, 24, 146, 26, Theme.BgSurfaceAlt, Theme.InkSecondary, Theme.BorderSubtle);
            ConfigureBadge(header, controlsProfileBadge, 616, 24, 146, 26, Theme.InfoBg, Theme.InfoText, Theme.BorderSubtle);
            ConfigureBadge(header, untestedModifiedBadge, 616, 24, 146, 26, Theme.BgSurfaceAlt, Theme.InkSecondary, Theme.BorderSubtle);

            resetPictureBtn = ButtonAt(header, "恢复本页默认", 772, 21, 140, 32, ButtonTone.Secondary, ButtonGlyph.Reset, () => RunAction(ResetPictureDefaults), false);
            BindTip(resetPictureBtn, "重置本页全部画面选项，包含语言、HDR 和视野。进阶参数保持原样。");
            resetControlsBtn = ButtonAt(header, "恢复控制默认", 772, 21, 140, 32, ButtonTone.Secondary, ButtonGlyph.Reset, () => RunAction(ResetControlsDefaults), false);
            resetUntestedBtn = ButtonAt(header, "恢复本页默认", 772, 21, 140, 32, ButtonTone.Secondary, ButtonGlyph.Reset, () => RunAction(ResetUntestedDefaults), false);
        }

        void BuildWorkspacePages()
        {
            for (int i = 0; i < 4; i++)
            {
                var page = new DoubleBufferedPanel
                {
                    BackColor = Theme.BgCanvas,
                    Bounds = new Rectangle(244, 74, 936, 600),
                    TabStop = false,
                    Visible = false
                };
                Controls.Add(page);
                tabPages[i] = page;
            }

            BuildRunPage(tabPages[0]);
            tabBuilt[0] = true;
        }

        void EnsureTabBuilt(int index)
        {
            if (index < 0 || index >= tabBuilt.Length || tabBuilt[index]) return;

            Panel page = tabPages[index];
            bool prevLoading = loading;
            loading = true;
            page.SuspendLayout();
            try
            {
                if (index == 1)
                {
                    BuildPicturePage(page);
                    foreach (SettingDef def in F10SettingsCatalog.PictureSettings)
                    {
                        SetSettingComboValue(def.Key, GetSettingValue(def.Key));
                        UpdateSettingRowAppearance(def.Key);
                    }
                }
                else if (index == 2)
                {
                    BuildUntestedPage(page);
                }
                else if (index == 3)
                {
                    BuildControlsPage(page);
                    SyncControlWidgetsFromState();
                }

                tabBuilt[index] = true;
                CaptureDesign(page);
                if (uiScale != 1f)
                    foreach (Control child in page.Controls) child.Scale(new SizeF(uiScale, uiScale));

                if (index == 1)
                {
                    UpdateLivePipelinePreview();
                    ReflowPictureGroups();
                }
                else if (index == 2)
                {
                    UpdateModifiedCounters();
                    ApplyUntestedFilter();
                }
                else if (index == 3)
                {
                    ApplyControlsFilter();
                }
            }
            finally
            {
                loading = prevLoading;
                page.ResumeLayout(true);
            }
        }

        void BuildBottomBar()
        {
            footer = new DoubleBufferedPanel
            {
                BackColor = Theme.BgFooter,
                Bounds = new Rectangle(244, 674, 936, 76),
                TabStop = false
            };
            footer.Paint += delegate(object sender, PaintEventArgs e)
            {
                using (var border = new Pen(Theme.BorderSubtle, 1f))
                    e.Graphics.DrawLine(border, 0, 0, footer.Width, 0);
            };
            Controls.Add(footer);

            statusDotPanel = new DoubleBufferedPanel
            {
                BackColor = Theme.BgFooter,
                Bounds = new Rectangle(24, 31, 14, 14),
                TabStop = false
            };
            statusDotPanel.Paint += delegate(object sender, PaintEventArgs e)
            {
                e.Graphics.SmoothingMode = SmoothingMode.AntiAlias;
                int sz = Math.Max(7, Math.Min(statusDotPanel.Width, statusDotPanel.Height) - 5);
                int ox = (statusDotPanel.Width - sz) / 2;
                int oy = (statusDotPanel.Height - sz) / 2;
                using (var brush = new SolidBrush(statusDotColor))
                    e.Graphics.FillEllipse(brush, ox, oy, sz, sz);
            };
            footer.Controls.Add(statusDotPanel);

            PlaceLabel(footer, status, "", 42, 19, 304, 38, Theme.InkSecondary);
            status.AutoEllipsis = true;

            ConfigureBadge(footer, unsavedBadge, 354, 25, 80, 26, Theme.WarnBg, Theme.WarnText, Theme.WarnBorder);
            unsavedBadge.Text = UiLang.T("未保存", "Unsaved");
            unsavedBadge.Visible = false;

            undoPresetBtn = ButtonAt(footer, "撤销预设", 442, 18, 122, 40, ButtonTone.Secondary, ButtonGlyph.Reset, () => RunAction(UndoLastPreset), false);
            undoPresetBtn.Enabled = false;
            save.Text = UiLang.T("保存设置", "Save Settings");
            save.Tone = ButtonTone.Secondary;
            save.Glyph = ButtonGlyph.Save;
            save.Font = fontBold;
            save.SetBounds(574, 18, 134, 40);
            save.Click += delegate { RunAction(SaveAllSettings); };
            footer.Controls.Add(save);

            start.Text = UiLang.T("启动游戏", "Launch Game");
            start.Tone = ButtonTone.Primary;
            start.Glyph = ButtonGlyph.Play;
            start.Font = fontBold;
            start.SetBounds(720, 16, 192, 44);
            start.Click += delegate
            {
                if (runningProcess == null) RunAction(Launch);
                else if (!stoppingGame) RunAction(RequestStopGame);
            };
            footer.Controls.Add(start);
        }

        protected override bool ProcessCmdKey(ref Message msg, Keys keyData)
        {
            if (keyData == (Keys.Control | Keys.F) && (activeTabIndex == 2 || activeTabIndex == 3))
            {
                DarkPopupList.CloseIfOpen();
                TextBox search = activeTabIndex == 2 ? untestedSearch : ctrlSearch;
                search.Focus();
                search.SelectAll();
            return true;
            }
            if (keyData == Keys.Escape && DarkPopupList.IsAnyOpen)
            {
                DarkPopupList.CloseIfOpen();
                return true;
            }
            if ((activeTabIndex == 2 && untestedSearch.Focused) || (activeTabIndex == 3 && ctrlSearch.Focused))
            {
                if (keyData == Keys.Escape) (untestedSearch.Focused ? untestedSearch : ctrlSearch).Clear();
                if (keyData == Keys.Escape || keyData == Keys.Enter) return true;
            }
            return base.ProcessCmdKey(ref msg, keyData);
        }

        public void SwitchTab(int index)
        {
            if (index < 0 || index >= tabPages.Length || index == activeTabIndex) return;
            DarkPopupList.CloseIfOpen();
            bool batch = Visible && IsHandleCreated;
            if (batch) NativeMethods.SetRedraw(this, false);
            try { ShowPage(index); }
            finally
            {
                if (batch)
                {
                    NativeMethods.SetRedraw(this, true);
                    Invalidate(true);
                }
            }
        }

        void ShowPage(int index)
        {
            EnsureTabBuilt(index);
            activeTabIndex = index;

            string[] titles =
            {
                "启动与运行",
                "画面预设",
                "进阶画质",
                "控制与键位"
            };
            string[] subtitles =
            {
                "选择画质方案，检查游戏目录与启动选项",
                "选择方案后，可在「进阶画质」查看覆盖项。",
                "默认显示常用项，搜索或开启专家模式可查看其他参数。",
                "选择操作习惯，搜索动作或按键。点击「捕获按键」重新绑定。"
            };

            headerTitle.Text = UiLang.Tr(titles[index]);
            headerSubtitle.Text = UiLang.Tr(subtitles[index]);

            for (int i = 0; i < tabPages.Length; i++)
            {
                bool on = i == index;
                tabPages[i].Visible = on;
                navButtons[i].Selected = on;
            }

            lowSpecToggle.Visible = diagnoseGpu.Visible = systemHealthBtn.Visible = runSummaryBadge.Visible = openLogHeaderBtn.Visible = index == 0;
            pictureModifiedBadge.Visible = resetPictureBtn.Visible = index == 1;
            untestedModifiedBadge.Visible = resetUntestedBtn.Visible = index == 2;
            controlsProfileBadge.Visible = resetControlsBtn.Visible = index == 3;
            ReflowWorkspace();
        }

        void BuildRunPage(Panel page)
        {
            // 当前方案与快捷预设
            runScroll = new DarkScrollPanel(936) { BackColor = Theme.BgCanvas };
            page.Controls.Add(runScroll);
            Panel body = runScroll.ContentHost;
            heroCard = Card(body, 24, 10, 888, 80);
            heroCard.FillColor = Color.FromArgb(20, 36, 46);
            heroCard.BackColor = heroCard.FillColor;
            heroCard.GradientBottomColor = Theme.BgSurface;
            heroCard.BorderColor = Theme.AccentBorder;

            PlaceLabel(heroCard, heroSummaryTitle, UiLang.Tr("当前渲染方案：读取中…"), 20, 13, 286, 24, Theme.InkPrimary);
            heroSummaryTitle.Font = fontHeading;
            heroSummaryTitle.AutoEllipsis = true;

            PlaceLabel(heroCard, heroSummarySub, "", 20, 39, 362, 28, Theme.InkSecondary);
            heroSummarySub.Font = fontSmall;

            for (int i = 0; i < F10SettingsCatalog.RenderPresetIds.Length; i++)
            {
                GraphicsPreset preset = F10SettingsCatalog.BuildRenderPreset(F10SettingsCatalog.RenderPresetIds[i]);
                var button = new DarkButton { Tone = ButtonTone.Secondary, Font = fontBold };
                button.SetBounds(396 + i * 96, 21, 90, 38);
                button.Click += delegate { RunAction(() => ApplyRenderPreset(preset.ResId, true)); };
                heroCard.Controls.Add(button);
                RegisterLang(delegate
                {
                    button.Text = preset.Title;
                    button.AccessibleName = preset.Title;
                    button.AccessibleDescription = preset.Hint;
                    hints.SetToolTip(button, preset.Hint);
                });
                quickPresets.Add(button);
            }

            // Card 1: 游戏目录
            dirCardPanel = Card(body, 24, 102, 888, 84);
            LabelAt(dirCardPanel, "游戏目录", 20, 9, 120, 24, Theme.InkPrimary).Font = fontHeading;
            LabelAt(dirCardPanel, "可直接拖入游戏文件夹", 146, 9, 410, 24, Theme.InkMuted).Font = fontSmall;
            ConfigureBadge(dirCardPanel, gameDirStatusBadge, 762, 8, 106, 24, Theme.AccentSoft, Theme.Accent, Theme.AccentBorder);

            dirCardPanel.Controls.Add(gameBox);
            gameBox.Font = Font;
            gameBox.SetBounds(20, 39, 622, 32);
            game.TextChanged += delegate
            {
                hints.SetToolTip(game, game.Text);
                UpdateGameDirBadge();
                if (!loading) MarkUnsaved();
            };

            ButtonAt(dirCardPanel, "选择目录", 652, 39, 108, 32, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(PickFolder), false);
            ButtonAt(dirCardPanel, "自动查找", 770, 39, 98, 32, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(FindFolder), false);

            runCard = Card(page, 24, 0, 888, 48);
            hiddenOptionHost = new Panel { Visible = false, TabStop = false, Bounds = new Rectangle(0, 0, 0, 0) };
            runCard.Controls.Add(hiddenOptionHost);

            string[] sections = { "常用", "手柄", "性能", "帧生成", "兼容", "图形工具", "低配优化" };
            string[] sectionsEn = { "General", "Pad", "Perf", "FG", "Compat", "Tools", "Low-Spec" };
            var panels = runPanels = new Panel[sections.Length];
            var chips = runChips = new FilterChip[sections.Length];
            for (int i = 0; i < sections.Length; i++)
            {
                int index = i;
                string secZh = sections[i];
                string secEn = sectionsEn[i];
                chips[i] = new FilterChip
                {
                    Text = UiLang.T(secZh, secEn), Font = fontSmall, Selected = i == 0,
                    Bounds = new Rectangle(12 + i * 70, 14, 68, 30)
                };
                RegisterLang(delegate { chips[index].Text = UiLang.T(secZh, secEn); chips[index].Invalidate(); });
                panels[i] = new DoubleBufferedPanel
                {
                    BackColor = Theme.BgSurface, Visible = i == 0,
                    Bounds = new Rectangle(8, 60, 872, 250)
                };
                panels[i].SuspendLayout();
                runCard.Controls.Add(chips[i]);
                body.Controls.Add(panels[i]);
                chips[i].Click += delegate
                {
                    DarkPopupList.CloseIfOpen();
                    for (int j = 0; j < panels.Length; j++)
                    {
                        chips[j].Selected = j == index;
                        panels[j].Visible = j == index;
                    }
                    ReflowWorkspace();
                    if (index == LowSpecTab || panels[index].Height > runScroll.ClientSize.Height)
                        runScroll.ScrollY = panels[index].Top;
                    else runScroll.BringRowIntoView(panels[index]);
                };
            }
            Panel general = panels[0], dualsense = panels[1], performance = panels[2], framegen = panels[3], diagnostics = panels[4], graphicsTools = panels[5];
            int[] cX = { 12, 302, 592 };
            int cW = 268;

            // --- Tab 0: 常用 / General ---
            BuildStackedCombo(general, "运行模式", cX[0], 9, cW, mode, UiLang.Choices("Xbox Series S（省显存）", "Xbox Series X（高画质）"));
            mode.SelectedIndexChanged += delegate
            {
                if (!loading) { MarkUnsaved(); UpdateSummaryBadges(); UpdateLivePipelinePreview(); }
            };
            BindTip(mode, "运行模式决定虚拟主机资源。只有「默认」画质方案随它切换底座，其余四档各自固定底座。",
                "Sets the virtual hardware profile. Only Default follows this mode. The other four presets use fixed graphics bases.");

            BuildStackedCombo(general, "帧率上限", cX[1], 9, cW, rateRun, F10SettingsCatalog.FrameRateChoices.Cast<object>().ToArray());
            BindTip(rateRun, () => F10SettingsCatalog.FrameRateSetting.Description);
            rateRun.SelectedIndexChanged += delegate
            {
                if (loading) return;
                SettingChoice chosenRate = rateRun.SelectedItem as SettingChoice;
                settingsValues["frame_rate"] = chosenRate != null ? chosenRate.Value : "default";
                SetSettingDirty("frame_rate");
                MarkUnsaved();
                UpdateSummaryBadges();
                UpdateLivePipelinePreview();
            };

            BuildStackedCombo(general, "输入方式", cX[2], 9, cW, input, UiLang.Choices("自动（键鼠与手柄）", "键鼠优先", "仅 SDL3（关闭原生 PS 功能）", "手柄模式（关闭 PS HID）", "手柄模式（开启 PS HID）"));
            BindTip(input, "自动模式优先让原生 HID 处理受支持的 PlayStation 手柄。仅 SDL3 和 Xbox 模式关闭原生 PS 功能。按键图标可单独设置。", "Auto prefers native HID for supported PlayStation pads. SDL3-only and Xbox modes disable native PS features. Button prompts are independent.");
            input.SelectedIndexChanged += delegate { if (!loading) MarkUnsaved(); };

            BuildStackedCombo(general, "显示模式", cX[0], 72, cW, displayMode, UiLang.Choices("默认（跟随 F10）", "无边框全屏", "窗口模式"));
            BindTip(displayMode, "对应 options.ini 的 display_mode（下次启动生效）：默认使用「无边框全屏」以 1:1 铺满屏幕，无需按 Alt+Enter 即可直接触发 FSR 代理交换链；也可按需改回「默认（跟随 F10）」或「窗口模式」。");
            displayMode.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("display_mode"); MarkUnsaved(); UpdateLivePipelinePreview(); } };

            CheckAt(general, hdrOutput, "HDR10 输出", cX[1], 93, cW);
            hdrOutput.Height = 24;
            BindTip(hdrOutput, "开启 HDR10 输出（与 F10「HDR10 输出」同步，下次启动生效；勾选设为 on，取消勾选恢复为 default 跟随默认，如需强制关闭请在 F10 页面选择「关」）。");
            hdrOutput.CheckedChanged += delegate
            {
                if (loading || syncingHdr) return;
                syncingHdr = true;
                try
                {
                    string hdrVal = hdrOutput.Checked ? "on" : "default";
                    settingsValues["hdr"] = hdrVal;
                    SetSettingDirty("hdr");
                    SetSettingComboValue("hdr", hdrVal);
                    UpdateSettingRowAppearance("hdr");
                    MarkUnsaved();
                    UpdateModifiedCounters();
                    UpdateLivePipelinePreview();
                    if (tabBuilt[1] && pictureModifiedOnly != null && pictureModifiedOnly.Checked) ReflowPictureGroups();
                }
                finally { syncingHdr = false; }
            };

            BuildStackedCombo(general, "按键提示图标", cX[2], 72, cW, prompts, UiLang.Choices("自动（跟随输入）", "键盘键帽", "Xbox 图标", "PlayStation 图标"));
            BindTip(prompts, "控制游戏内 HUD 显示的按键提示图标（下次启动生效）：自动跟随输入方式，或固定为键盘键帽 / Xbox / PlayStation。");
            prompts.SelectedIndexChanged += delegate { if (!loading) MarkUnsaved(); };

            AddDivider(general, 12, 135, 848);

            Label pacingTitle = BuildStackedCombo(general, "帧节奏模式", cX[0], 139, cW, framePacing, UiLang.Choices("自适应阻塞翻转（默认）", "均匀帧步调", "关闭"));
            BindTip(framePacing, "对应 options.ini 的 frame_pacing / CINDER_FRAME_PACING：自适应阻塞翻转配合三缓冲交换链减少卡顿与追赶抖动；也可切回传统「均匀帧步调」或「关闭」。", "Sets frame_pacing / CINDER_FRAME_PACING: adaptive blocking flip pacing with 3-buffer swap chain reduces hitch catch-up jitter; switch to legacy even pacing or off if needed.");
            framePacing.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("frame_pacing"); dirtyOptionKeys.Add("even_pacing"); MarkUnsaved(); } };

            Label buffersTitle = BuildStackedCombo(general, "交换链缓冲数", cX[1], 139, cW, swapchainBuffers, UiLang.Choices("3 缓冲（默认）", "2 缓冲", "4 缓冲"));
            BindTip(swapchainBuffers, "对应 CINDER_SWAPCHAIN_BUFFERS：原生交换链默认升级为 3 缓冲以配合自适应帧节奏并降低掉帧抖动，可按需切回 2 或测试 4。", "Sets CINDER_SWAPCHAIN_BUFFERS: native swap chain defaults to 3 buffers for adaptive pacing; switch to 2 or 4 to compare.");
            swapchainBuffers.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("swapchain_buffers"); MarkUnsaved(); } };

            CheckAt(general, physicalKeys, "物理键位（AZERTY）", cX[0], 197, cW);
            CheckAt(general, pauseMenu, "暂停菜单入口（实验）", cX[2], 197, cW);
            physicalKeys.Height = pauseMenu.Height = 24;
            BindTip(physicalKeys, "按键盘位置映射移动等字母键。法语键盘可用 ZQSD，原有绑定仍按美式位置保存。",
                "Use physical letter positions, including ZQSD on French keyboards. Bindings retain US positions.");
            BindTip(pauseMenu, "在支持的游戏版本中，用 Cinder 菜单替换暂停页的商店入口。关闭后恢复商店，F10 始终可用。",
                "Replace Store with the Cinder menu on supported builds. Disable to restore Store. F10 still works.");
            physicalKeys.CheckedChanged += delegate {
                SetPhysicalKeys(physicalKeys.Checked);
                if (!loading) { dirtyOptionKeys.Add("physical_keys"); MarkUnsaved(); }
            };
            pauseMenu.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("pause_menu"); MarkUnsaved(); } };

            CheckAt(general, minimizeOnLaunch, "游玩自动最小化", cX[0], 223, cW);
            minimizeOnLaunch.Height = 24;
            BindTip(minimizeOnLaunch, "点击「启动游戏」后自动最小化启动器窗口以减少桌面叠加干扰；游戏退出后自动恢复窗口。");
            minimizeOnLaunch.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            CheckAt(general, intro, "保留开场动画", cX[1], 223, cW);
            intro.Height = 24;
            intro.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            CheckAt(general, hidePipelineBanner, "隐藏编译横幅", cX[2], 223, cW);
            hidePipelineBanner.Height = 24;
            BindTip(hidePipelineBanner, "设置 CINDER_HIDE_PIPELINE_BANNER=1：隐藏屏幕顶部的“Compiling pipelines”进度条，不影响启动等待与后台管线编译。");
            hidePipelineBanner.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            // --- Tab 2: 性能 / Perf (streamlined high-value controls) ---
            Label budgetLbl = LabelAt(performance, "流式预算", cX[0], 9, cW, 18, Theme.InkSecondary);
            budgetLbl.Font = fontSmall;
            performance.Controls.Add(budgetBox);
            budgetBox.Font = Font;
            budgetBox.SetBounds(cX[0], 29, cW, 32);
            BindTip(budget, "建议保持 default（<10 GB 显存卡会自动降为显存的 1/3；Series S 默认约 3977 MB / X 约 6236 MB）。v1.3.1-rc.3/rc.4 提示：请勿在小显存卡手动设过低，否则易导致纹理缺失或剧情流式等待崩溃 (+0x2279daa)；省显存请改用 Series S 并降低 F10 纹理细节。");
            budget.TextChanged += delegate { if (!loading) MarkUnsaved(); };

            Label cardBudgetLbl = LabelAt(performance, "显存上限", cX[1], 9, cW, 18, Theme.InkSecondary);
            cardBudgetLbl.Font = fontSmall;
            performance.Controls.Add(cardBudgetBox);
            cardBudgetBox.Font = Font;
            cardBudgetBox.SetBounds(cX[1], 29, cW, 32);
            BindTip(cardBudget, "v1.3.0 新增 --card-budget：限制运行层感知的显卡显存上限（default 为系统默认，填写整数 MB 可为多开或低显存场景留出余量）。");
            cardBudget.TextChanged += delegate { if (!loading) MarkUnsaved(); };

            BuildStackedCombo(performance, "预编译线程", cX[2], 9, cW, threads, new object[] { new LangChoice("自动（运行层决定）") }
                .Concat(Enumerable.Range(1, 32).Select(n => n.ToString(CultureInfo.InvariantCulture))).ToArray());
            BindTip(threads, "运行层根据可用逻辑处理器和物理内存选择线程数，AMD 显卡自动模式最多 8 线程。手动指定 1～32 会跳过内存分档，线程越多，编译时的 CPU 和内存开销通常越大。");
            threads.SelectedIndexChanged += delegate { if (!loading) MarkUnsaved(); };

            BuildStackedCombo(performance, "GPU 命令队列", cX[0], 72, cW, gpuQueue, UiLang.Choices("单队列（推荐 AMD）", "默认队列"));
            BindTip(gpuQueue, "RX 6000、RX 7000 和 RX 9000 系列优先使用「单队列」，可减少 AMD 多队列同步开销。NVIDIA 或 Intel 显卡保持「默认队列」。遇到掉驱或异常时切回默认队列做对照。", "Use Single Queue first on RX 6000, RX 7000, and RX 9000 to reduce AMD multi-queue synchronization overhead. Keep Default Queue for NVIDIA or Intel. Switch back to Default for a driver-crash comparison.");
            gpuQueue.SelectedIndexChanged += delegate { if (!loading) MarkUnsaved(); };

            BuildStackedCombo(performance, "CPU 优先级", cX[1], 72, cW, cpuPriority, UiLang.Choices("标准", "较高（推荐）", "高"));
            BindTip(cpuPriority, "调整游戏进程在 Windows 中的 CPU 调度优先级：推荐「较高」以减少后台干扰；若影响系统响应可改回「标准」。");
            cpuPriority.SelectedIndexChanged += delegate { if (!loading) MarkUnsaved(); };

            BuildStackedCombo(performance, "CPU 轮询", cX[2], 72, cW, waitSpin,
                new object[] { new SettingChoice("0", "关"), new SettingChoice("50", "50 µs"), new SettingChoice("100", "100 µs") });
            BindTip(waitSpin, "设置 CINDER_WAIT_SPIN_US，在游戏单对象等待前短暂轮询。可能减少唤醒延迟，也会占用 CPU 时间。建议同路段对比关闭和 50 µs。");
            waitSpin.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("wait_spin_us"); MarkUnsaved(); } };

            BuildStackedCombo(performance, "流式暂存", cX[0], 135, cW, dstorageStaging,
                new object[] { new SettingChoice("default", "运行层默认 (32 MiB)"), new SettingChoice("64", "64 MiB"), new SettingChoice("128", "128 MiB") });
            BindTip(dstorageStaging, "DirectStorage 读取和解压请求共享的暂存预算。启动器默认 128 MiB，可切回 64 MiB 对比同一路线的加载和卡顿情况。");
            dstorageStaging.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dstorage_staging_mb"); MarkUnsaved(); } };

            BuildStackedCombo(performance, "纹理常驻预算", cX[1], 135, cW, keptMips, KeptMipsChoices.Cast<object>().ToArray());
            BindTip(keptMips, "按显存容量选择，不按系列选择。8 GB 卡保持默认或 0，12 GB 卡可试 1024 MB，20 GB 卡（例如 RX 7900 XT/XTX）可试 2048 MB，只有确认余量充足时再试 3072 MB。数值越大越少重读贴图，也会增加常驻显存。", "Choose by VRAM, not by GPU family. Keep Default or 0 on 8 GB cards. A 12 GB card can try 1024 MB. A 20 GB card such as RX 7900 XT/XTX can try 2048 MB, then 3072 MB only with clear headroom. Higher values reduce texture rereads but consume more resident VRAM.");
            keptMips.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("kept_mips_mb"); MarkUnsaved(); } };

            BuildStackedCombo(performance, "游戏线程优先级上限", cX[2], 135, cW, titlePriorityMax, TitlePriorityMaxChoices.Cast<object>().ToArray());
            BindTip(titlePriorityMax,
                "对应 CINDER_TITLE_PRIORITY_MAX（零缓存重建）。混合大小核或高线程 CPU 保持关闭；≤12 逻辑线程 CPU（如 6 核 12 线程）选自动可将游戏 HIGHEST 工作线程压回 Normal 并保留音频 TIME_CRITICAL(15)。",
                "Maps to CINDER_TITLE_PRIORITY_MAX (zero cache rebuild). Keep Off on hybrid or >12T CPUs; Auto demotes title HIGHEST workers to Normal on <=12T CPUs while preserving audio TIME_CRITICAL (15).");
            titlePriorityMax.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("title_priority_max"); MarkUnsaved(); } };

            AddDivider(performance, 12, 192, 848);

            CheckAt(performance, pipelineFreezeGuard, "管线防冻 (8ms)", cX[0], 198, cW);
            pipelineFreezeGuard.Height = 24;
            BindTip(pipelineFreezeGuard, "默认建议开启，用于把部分管线等待分摊到每帧最多 8 ms，降低首次进场的长停顿。若出现 CPU 占用过高、载入尾部变长或想做纯净 A/B，对比关闭。它独立于画面预设。", "Keep this On by default. It spreads some pipeline waiting across frames with an 8 ms per-frame budget, reducing long first-entry stalls. Compare Off if CPU use rises or loading tails become longer. It is independent from graphics presets.");
            pipelineFreezeGuard.CheckedChanged += delegate
            {
                if (!loading)
                {
                    pipelineWaitMs = pipelineFreezeGuard.Checked ? "8" : "0";
                    keepWorldLoad = pipelineFreezeGuard.Checked ? "on" : "off";
                    dirtyOptionKeys.Add("pipeline_wait_ms");
                    dirtyOptionKeys.Add("keep_world_load");
                    MarkUnsaved();
                }
            };

            CheckAt(performance, lowRamGuard, "禁用历史热管线常驻", cX[1], 198, cW);
            lowRamGuard.Height = 24;
            BindTip(lowRamGuard, "显存或系统提交空间紧张时再开启。它会禁止历史已绘制管线继续常驻，降低内存峰值，但可能增加重新编译或重新加载。RX 6000/7000/9000 都按实际显存和内存决定，不按系列强制开启。", "Enable this when VRAM or system commit space is tight. It stops previously drawn pipelines from staying resident, lowering the memory peak at the cost of more recompiles or reloads. Decide by actual VRAM and RAM on RX 6000, RX 7000, and RX 9000 rather than by series alone.");
            lowRamGuard.CheckedChanged += delegate { if (!loading) { MarkUnsaved(); UpdateLivePipelinePreview(); RefreshHardwareTelemetry(); } };

            CheckAt(performance, audioLock, "音频锁内存", cX[2], 198, cW);
            audioLock.Height = 24;
            BindTip(audioLock, "开启后尝试将 APU 音频堆页面锁在物理内存中（合计最多 1 GiB），减少长时间游玩时因换页导致的音频中断。");
            audioLock.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            CheckAt(performance, warmCompute, "启动预热计算管线", cX[0], 224, cW);
            warmCompute.Height = 24;
            BindTip(warmCompute, "RX 6000、RX 7000、RX 9000 都按容量判断：显存至少 16 GB 且系统内存至少 24 GB 时可开启，启动阶段预热延迟计算管线并释放，减少首次进图卡顿。8/12 GB 卡或内存较小的机器保持关闭或自动。", "On RX 6000, RX 7000, and RX 9000, decide by capacity. Enable when VRAM is at least 16 GB and system RAM at least 24 GB to warm delayed compute pipelines at startup and reduce the first-entry hitch. Keep Off or Auto on 8/12 GB cards or systems with less RAM.");
            warmCompute.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            // --- Tab 3: 帧生成 / FG ---
            LabelAt(framegen, "帧生成与交换链", 12, 6, 530, 24, Theme.InkPrimary).Font = fontHeading;
            LabelAt(framegen, "高倍率 XeSS 会修改第三方 DLL 内存，默认保持 2×，需要明确开启补丁。", 12, 30, 848, 18, Theme.InkSecondary).Font = fontSmall;

            BuildStackedCombo(framegen, "XeSS FG 倍率", cX[0], 54, cW, xefgMult, UiLang.Choices("2×（默认）", "3×（解锁）", "4×（解锁）", "6×（实验）"));
            BindTip(xefgMult, "默认 2×。3×、4× 和实验性 6× 还需手动允许 XeSS FG 内存补丁。", "Defaults to 2x. 3x, 4x and experimental 6x also require the XeSS FG memory patch.");
            xefgMult.SelectedIndexChanged += delegate
            {
                ApplyXeFgControlState();
                if (loading) return;
                xefgUnlock.Checked = false;
                dirtyOptionKeys.Add("xefg_mult");
                dirtyOptionKeys.Add("xefg_unlock");
                SyncXeRate(true);
                MarkUnsaved();
                UpdateLivePipelinePreview();
            };

            BuildStackedCombo(framegen, "FSR 帧生成版本", cX[1], 54, cW, fsrFgVersion,
                new object[] { new SettingChoice("default", "自动（驱动最新）"), new SettingChoice("3.1", "固定 3.1（防 RX 9000 掉驱）") });
            BindTip(fsrFgVersion, "RX 6000 和 RX 7000 通常保持「自动」。RX 9000 也先用「自动」，只有启用 FSR 帧生成后出现掉驱、黑屏或初始化异常时改为「固定 3.1」做对照。它只影响 FSR 帧生成版本，不改变画面预设。", "Keep Auto on RX 6000 and RX 7000. Start with Auto on RX 9000 too, and switch to Fixed 3.1 only if FSR Frame Generation causes a driver reset, black screen, or initialization failure. This changes only the FSR FG version and does not change a graphics preset.");
            fsrFgVersion.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("fsr_fg_version"); MarkUnsaved(); } };

            BuildStackedCombo(framegen, "AMD FSR 代际", cX[2], 54, cW, fsrVersion, UiLang.Choices("自动（RX 9000→4 / 旧卡→3.1）", "固定 FSR 3.1", "固定 FSR 4"));
            BindTip(fsrVersion, "对应 CINDER_FSR_VERSION：自动模式下 RX 9000（RDNA 4）默认选 FSR 4，RX 6000/7000 默认选 FSR 3.1；也可手动固定做对照。", "Sets CINDER_FSR_VERSION: Auto picks FSR 4 on RX 9000 (RDNA 4) and FSR 3.1 on older AMD GPUs.");
            fsrVersion.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("fsr_version"); MarkUnsaved(); } };

            BuildStackedCombo(framegen, "最大帧延迟", cX[0], 114, cW, frameLatency, FrameLatencyChoices.Cast<object>().ToArray());
            frameLatency.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("frame_latency"); MarkUnsaved(); } };

            BuildStackedCombo(framegen, "FG 后端", cX[1], 114, cW, fgBackend, FgBackendChoices.Cast<object>().ToArray());
            fgBackend.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("fg_backend"); MarkUnsaved(); } };

            AddDivider(framegen, 12, 174, 848);

            CheckAt(framegen, xefgUnlock, "XeSS FG 内存补丁", cX[0], 184, cW);
            xefgUnlock.Height = 24;
            BindTip(xefgUnlock, "默认关闭。仅在选择更高倍率后可启用。运行时会修改 XeSS-FG DLL 内存，可能导致崩溃；关闭时保持 2×。",
                "Off by default. Higher multipliers require explicit permission to patch XeSS-FG DLL memory. This can crash the game. Leave off for 2x.");
            xefgUnlock.CheckedChanged += delegate
            {
                if (loading) return;
                dirtyOptionKeys.Add("xefg_unlock");
                dirtyOptionKeys.Add("xefg_mult");
                MarkUnsaved();
                UpdateLivePipelinePreview();
            };

            CheckAt(framegen, xefgPacing, "XeSS FG 独立节拍", cX[1], 184, cW);
            xefgPacing.Height = 24;
            BindTip(xefgPacing, "默认关闭。开启后为 XeSS-FG 使用独立帧槽节拍，适合进行单变量稳定性和帧时间对比。", "Off by default. Uses independent frame-slot pacing for XeSS-FG. Enable it for a single-variable stability or frame-time comparison.");
            xefgPacing.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("xefg_pacing"); MarkUnsaved(); } };

            CheckAt(framegen, fsrProxy, "FSR 代理交换链", cX[2], 184, cW);
            fsrProxy.Height = 24;
            BindTip(fsrProxy, "这是独立的 FSR 运行选项，切换画面预设不会修改它。RX 6000/7000/9000 使用 FSR 2x 帧生成且为 8-bit SDR 时，可开启以改善帧步调和 UI 合成。开启 HDR10、窗口模式或不使用 FSR 帧生成时保持关闭或自动退回手动路径。", "This is an independent FSR runtime option and is preserved when switching graphics presets. On RX 6000/7000/9000, try On with FSR 2x Frame Generation in 8-bit SDR to improve frame pacing and UI composition. Keep it Off when using HDR10, Windowed mode, or no FSR Frame Generation.");
            fsrProxy.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("fsr_proxy"); MarkUnsaved(); UpdateSummaryBadges(); UpdateLivePipelinePreview(); } };

            // --- Tab 4: 兼容 / Compat ---
            LabelAt(diagnostics, "排查运行问题", 12, 9, 530, 24, Theme.InkPrimary).Font = fontHeading;
            CheckAt(diagnostics, d3d12Dred, "D3D12 崩溃诊断", cX[0], 36, cW);
            d3d12Dred.Height = 24;
            BindTip(d3d12Dred, "平时默认关闭以减少每帧命令列表 CPU 插桩开销；仅在遇到显卡掉驱动需抓定位日志时临时开启（CINDER_D3D12_DRED=1）。");
            d3d12Dred.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            CheckAt(diagnostics, sessionWatch, "会话提交监控", cX[1], 36, cW);
            sessionWatch.Height = 24;
            BindTip(sessionWatch, "开启后每分钟向 play.log 追加帧率、GPU 等待、内存池变化及提交量统计。日常默认关闭，基础 memory 日志仍会记录进程和系统提交量。");
            sessionWatch.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            CheckAt(diagnostics, preload, "仅预编译管线后退出", cX[2], 36, cW);
            preload.Height = 24;
            preload.CheckedChanged += delegate { UpdateButtons(); };

            CheckAt(diagnostics, crashDump, "进程外崩溃转储", cX[0], 62, cW);
            crashDump.Height = 24;
            BindTip(crashDump, "对应 CINDER_CRASH_DUMP：默认开启，在崩溃时由独立子进程安全写入内存转储（保留最新 3 份）；取消勾选将设为 0。", "Controls CINDER_CRASH_DUMP: writes minidumps out-of-process on crash (keeps latest 3); uncheck to set 0.");
            crashDump.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("crash_dump"); MarkUnsaved(); } };

            LabelAt(diagnostics, "复现闪退时可临时打开诊断与监控，在「查看日志」中检查本次记录。仅预编译会在完成后退出。", 12, 88, 848, 20, Theme.InkSecondary).Font = fontSmall;
            AddDivider(diagnostics, 12, 112, 848);
            LabelAt(diagnostics, "小显存显卡兼容", 12, 120, 530, 24, Theme.InkPrimary).Font = fontHeading;

            BuildStackedCombo(diagnostics, "AMD 显存打包", cX[0], 148, cW, packCopies,
                new object[] { new SettingChoice("default", "自动"), new SettingChoice("on", "开"), new SettingChoice("off", "关") });
            BindTip(packCopies, "按显存容量选择，不按 6000/7000/9000 系列选择。8 GB 卡可选「开」以节省约 430 MB 显存，12 GB 及以上通常保持「关」或「自动」。开启后可能增加 COPY 开销。", "Choose by VRAM, not by the RX 6000/7000/9000 family. An 8 GB card can use On to save about 430 MB of VRAM. Cards with 12 GB or more should usually stay Off or Auto. On can add COPY overhead.");
            packCopies.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("pack_copies"); MarkUnsaved(); } };

            BuildStackedCombo(diagnostics, "纹理池块大小", cX[1], 148, cW, texBlockMb, TexBlockMbChoices.Cast<object>().ToArray());
            BindTip(texBlockMb,
                "对应 CINDER_TEX_BLOCK_MB（零缓存重建）。调整 D3D12MA 纹理池块大小（默认 64 MiB，小显存可选 auto/32 MiB）；RDNA 4 自动禁用，≥16 GB 显卡保持默认即可。",
                "Maps to CINDER_TEX_BLOCK_MB (zero cache rebuild). Sets D3D12MA texture pool block size (default 64 MiB; 32 MiB for small VRAM). Disabled on RDNA 4; keep Default on >=16 GB GPUs.");
            texBlockMb.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("tex_block_mb"); MarkUnsaved(); } };

            CheckAt(diagnostics, residencyAliasPool, "低显存防掉帧", cX[2], 166, cW);
            residencyAliasPool.Height = 24;
            BindTip(residencyAliasPool, "仅用于 8 GB 或更低显存的卡，RX 6000/7000/9000 都以实际显存为准。8 GB 卡遇到贴图切换掉帧时可开启，10 GB 及以上通常关闭，20 GB 卡开启基本没有收益。它提高共享别名池的显存驻留优先级。", "Use this for cards with 8 GB or less VRAM, regardless of RX 6000/7000/9000 family. An 8 GB card with texture-streaming drops can try On. Cards with 10 GB or more should usually stay Off, with little benefit at 20 GB. It raises residency priority for the shared alias pool.");
            residencyAliasPool.CheckedChanged += delegate { if (!loading) MarkUnsaved(); };

            LabelAt(diagnostics, "适用于显存不足 10 GB 的 AMD 显卡。10 GB 及以上显存通常保持关闭。", 12, 208, 848, 22, Theme.InkSecondary).Font = fontSmall;

            // --- Tab 1: 手柄 / Pad (DualSense) ---
            LabelAt(dualsense, "DualSense 手柄", 12, 4, 848, 20, Theme.InkPrimary).Font = fontHeading;
            LabelAt(dualsense, "蓝牙音频默认关闭，保留普通振动。自动选项可在 F10 调节。", 12, 26, 848, 18, Theme.InkSecondary).Font = fontSmall;
            int[] padX = { 12, 228, 444, 660 };
            const int padWidth = 200;
            object[] padAutoOnChoices = UiLang.Choices("自动（默认开）", "强制开启 (1)", "关闭 (0)");

            BuildStackedCombo(dualsense, "DualSense 蓝牙音频", padX[0], 48, padWidth, dualsenseBluetooth,
                F10SettingsCatalog.DualSenseBluetoothChoices.Cast<object>().ToArray());
            BindTip(dualsenseBluetooth, "触觉和扬声器各自遵循对应开关。关闭时保留普通振动。");
            dualsenseBluetooth.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_bluetooth"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "音频触觉", padX[1], 48, padWidth, dualsenseHaptics, UiLang.Choices("自动", "强制开启 (1)", "关闭 (0)"));
            BindTip(dualsenseHaptics, "控制音频触觉。USB 模式需匹配的四声道端点。");
            dualsenseHaptics.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_haptics"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "手柄内置扬声器", padX[2], 48, padWidth, dualsenseSpeaker, padAutoOnChoices);
            BindTip(dualsenseSpeaker, "通过手柄扬声器播放电话、无线电和提示音。");
            dualsenseSpeaker.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_speaker"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "手柄扬声器音量增益", padX[3], 48, padWidth, dualsenseSpeakerDb, UiLang.Choices("自动（0 dB）", "-12 dB（较轻）", "-6 dB（柔和）", "-3 dB", "0 dB（标准）", "+3 dB（洪亮）", "+6 dB（最大）"));
            BindTip(dualsenseSpeakerDb, "调节手柄扬声器音量。自动模式可在 F10 调节。");
            dualsenseSpeakerDb.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_speaker_db"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "自适应扳机总开关", padX[0], 108, padWidth, dualsenseTriggers, UiLang.Choices("自动（有线启用）", "强制开启 (1)", "关闭 (0)"));
            BindTip(dualsenseTriggers, "自动模式检测有线手柄，可在 F10 调节。");
            dualsenseTriggers.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_triggers"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "自适应扳机风格", padX[1], 108, padWidth, dualsenseTriggerStyle, UiLang.Choices("自动（F10 / 原版）", "增强模式", "原版模式（PS5 默认）", "关闭扳机阻力"));
            BindTip(dualsenseTriggerStyle, "增强模式按武器、刹车和油门调整扳机阻力。");
            dualsenseTriggerStyle.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_trigger_style"); MarkUnsaved(); } };

            object[] sideChoices = UiLang.Choices("跟随全局", "强", "中", "弱", "关闭");
            BuildStackedCombo(dualsense, "L2 扳机力度", padX[2], 108, padWidth, dualsenseTriggerL2, sideChoices);
            BindTip(dualsenseTriggerL2, "单独调节 L2 扳机阻力。");
            dualsenseTriggerL2.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_trigger_l2"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "R2 扳机力度", padX[3], 108, padWidth, dualsenseTriggerR2, sideChoices);
            BindTip(dualsenseTriggerR2, "单独调节 R2 扳机阻力。");
            dualsenseTriggerR2.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_trigger_r2"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "触觉 1.5 kHz 低通滤波", padX[0], 168, padWidth, dualsenseLowpass, padAutoOnChoices);
            BindTip(dualsenseLowpass, "滤除触觉信号的高频噪声。");
            dualsenseLowpass.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_lowpass"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "警车无线电路由至手柄", padX[1], 168, padWidth, dualsensePoliceRadio, padAutoOnChoices);
            BindTip(dualsensePoliceRadio, "通缉或驾驶警车时，通过手柄播放警用无线电。");
            dualsensePoliceRadio.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_police_radio"); MarkUnsaved(); } };

            BuildStackedCombo(dualsense, "R2 自适应限速阻尼", padX[2], 168, padWidth, dualsenseSpeedLimiter, padAutoOnChoices);
            BindTip(dualsenseSpeedLimiter, "驾驶时在 R2 行程中段增加阻力。");
            dualsenseSpeedLimiter.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dualsense_speed_limiter"); MarkUnsaved(); } };

            Label dsNote = LabelAt(dualsense, "", 12, 226, 848, 18, Theme.InkMuted);
            dsNote.Font = fontMicro;
            Action padAvailability = delegate
            {
                string backend = InputValues[Math.Max(0, input.SelectedIndex)];
                bool native = backend != "sdl" && backend != "xbox";
                foreach (var control in dualsense.Controls.OfType<DarkComboBox>()) control.Enabled = native || control == padDisconnect;
                dsNote.ForeColor = native ? Theme.InkMuted : Theme.WarnText;
                dsNote.Text = native
                    ? UiLang.T("USB 触觉需要匹配的四声道音频端点。", "USB haptics require a matching four-channel audio endpoint.")
                    : UiLang.T("原生 PS 功能已关闭。可在「常用 → 输入方式」开启。", "Native PS features are off. Enable them under General → Input.");
            };
            input.SelectedIndexChanged += delegate { padAvailability(); };
            RegisterLang(padAvailability);

            BuildStackedCombo(dualsense, "手柄断连", padX[3], 168, padWidth, padDisconnect,
                UiLang.Choices("正常断开", "自动暂停 (150 ms)", "中性保活 (20 s)"));
            BindTip(padDisconnect, "最后一个手柄掉线时暂停，或保留中性输入等待原设备重连。", "Pause after losing all controllers, or keep neutral input while waiting for the same device.");
            padDisconnect.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("pad_disconnect"); MarkUnsaved(); } };

            // --- Tab 5: 图形工具 / Tools + Hidden legacy backing controls ---
            BuildExpertPanel(graphicsTools);
            InitHiddenLegacyOptions(hiddenOptionHost);
            BuildLowSpecPanel(panels[LowSpecTab]);

            // Header bar toggles & buttons
            CheckAt(runCard, runExpert, "专家模式", 442, 15, 96);
            runExpert.Font = fontSmall;

            CheckAt(runCard, hardwareAutoAdapt, "硬件自适应", 544, 15, 114);
            hardwareAutoAdapt.Font = fontSmall;
            BindTip(hardwareAutoAdapt,
                "开启后，首次启用或检测到 CPU / 内存 / 显卡变更时自动适配安全运行参数，不覆盖您手动调整的画质偏好；关闭则完全尊重手动设置。",
                "When enabled, automatically adapts safe runtime options on first run or hardware upgrades without overwriting your manual picture preferences. Disable to keep full manual control.");
            hardwareAutoAdapt.CheckedChanged += delegate
            {
                if (!loading) MarkUnsaved();
            };

            recommendBtn = ButtonAt(runCard, "硬件建议", 666, 14, 100, 30, ButtonTone.Secondary, ButtonGlyph.None, ShowHardwareRecommendDialog, false);
            BindTip(recommendBtn, "查看本机硬件识别详情、硬件自适应预览和社区建议。保存或启动后写入。", "View detected hardware details, preview adaptive runtime tuning, and review community advice. Save or launch to write.");
            zipLogsBtn = ButtonAt(runCard, "打包日志", 774, 14, 96, 30, ButtonTone.Secondary, ButtonGlyph.Log, RunZipLogs, false);
            BindTip(zipLogsBtn, "调用 bin\\cinder.exe zip-logs 生成问题排查压缩包（含 play.log 与崩溃诊断），并定位到 Cinder\\logs 目录。");

            var expertControls = new Control[] { pacingTitle, framePacing, buffersTitle, swapchainBuffers,
                physicalKeys, pauseMenu };
            runExpert.CheckedChanged += delegate
            {
                foreach (var control in expertControls) control.Visible = runExpert.Checked;
                UpdateRunTabs(false);
            };
            lowSpecToggle.CheckedChanged += delegate
            {
                if (loading) return;
                lowSpecMode = lowSpecToggle.Checked ? "on" : "off";
                UpdateRunTabs(lowSpecToggle.Checked);
                RefreshLowSpecSummary();
                if (!lowSpecToggle.Checked) runScroll.ScrollToTop();
                MarkUnsaved();
            };
            foreach (var control in expertControls) control.Visible = false;
            UpdateRunTabs(false);

            foreach (Panel panel in panels) panel.ResumeLayout(false);

            // Card 3: 快捷键
            tipCard = Card(body, 24, 532, 888, 56);
            Label tipKeyHead = LabelAt(tipCard, "快捷键", 20, 6, 76, 22, Theme.InkPrimary);
            tipKeyHead.Font = fontBold;

            int kx = 102;
            kx = AddKeycapHint(tipCard, "F10", "设置菜单", kx, 6);
            kx = AddKeycapHint(tipCard, "F9", "性能面板", kx + 14, 6);
            kx = AddKeycapHint(tipCard, "F7", "第一人称", kx + 14, 6);
            kx = AddKeycapHint(tipCard, "F8", "镜头回正", kx + 14, 6);
            AddKeycapHint(tipCard, "Alt+Enter", "全屏切换", kx + 14, 6);

            PlaceLabel(tipCard, tipAdvisoryLabel, UiLang.Tr("可在「核心与超分」中单独调整分辨率、超分、帧生成和语言。"), 20, 30, 848, 20, Theme.InkMuted);
            tipAdvisoryLabel.Font = fontSmall;
            foreach (Panel section in panels)
                foreach (Control child in section.Controls)
                    if (child.TabStop) child.Enter += (sender, args) => runScroll.BringRowIntoView((Control)sender);
            foreach (Control child in toolsScrollPanel.ContentHost.Controls)
                if (child.TabStop) child.Enter += (sender, args) => runScroll.BringRowIntoView((Control)sender);
            foreach (Control child in heroCard.Controls.Cast<Control>().Concat(dirCardPanel.Controls.Cast<Control>()))
                if (child.TabStop || child == gameBox) child.Enter += (sender, args) => runScroll.BringRowIntoView((Control)sender);
            foreach (Control child in sideDetails.Controls)
                if (child.TabStop) child.Enter += (sender, args) =>
                    (sideDetails.Parent == sideScroll.ContentHost ? sideScroll : runScroll).BringRowIntoView((Control)sender);
        }

        void InitHiddenLegacyOptions(Panel hidden)
        {
            // Keep retired/internal/always-on options bound off-screen so hand-edited options.ini keys,
            // defaults, TOML import/export, Undo, and Recovery preserve 100% backward compatibility.
            ComboAt(hidden, rtStagePostBuild, 0, 0, 120, "rt_stage_post_build", UiLang.Choices("自动（仅 RDNA 2）", "强制开启 (1)", "强制关闭 (0)"));
            ComboAt(hidden, driverCacheWarm, 0, 0, 120, "driver_cache_warm", UiLang.Choices("自动（仅 NV 原生）", "强制开启 (1)", "关闭 (0)"));
            ComboAt(hidden, retireHoldHeaps, 0, 0, 120, "retire_hold_heaps", UiLang.Choices("自动（A 卡开启防页故障）", "强制开启 (1)", "关闭 (0)"));
            ComboAt(hidden, recordPriorityLevel, 0, 0, 120, "record_priority_level", UiLang.Choices("+2 最高（默认）", "+1 较高（降档）"));
            ComboAt(hidden, copyEnhancedBarrier, 0, 0, 120, "copy_enhanced_barrier", UiLang.Choices("自动（A 卡关闭防掉驱）", "强制关闭 (0)", "强制开启 (1)"));
            ComboAt(hidden, dstoragePriority, 0, 0, 120, "dstorage_priority", UiLang.Choices("自动（≤12 线程 Normal）", "Normal（防流式卡顿）", "Below（旧默认降优）"));
            ComboAt(hidden, precompileGuard, 0, 0, 120, "precompile_guard", UiLang.Choices("自动", "开", "关"));
            ComboAt(hidden, treeLodScale, 0, 0, 120, "tree_lod_scale",
                Enumerable.Range(1, 10).Select(n => (object)new SettingChoice(n.ToString(CultureInfo.InvariantCulture), n + "×")).ToArray());
            hidden.Controls.Add(treeRequestMarginBox);
            ComboAt(hidden, dstorageBudget, 0, 0, 120, "dstorage_budget",
                new object[] { new SettingChoice("auto", "自动"), new SettingChoice("3", "3"), new SettingChoice("4", "4") });
            ComboAt(hidden, stagingPoolMb, 0, 0, 120, "staging_pool_mb",
                new object[] { new SettingChoice("auto", "自动"), new SettingChoice("16", "16 MiB"), new SettingChoice("32", "32 MiB") });
            ComboAt(hidden, stagingThresholdMb, 0, 0, 120, "staging_threshold_mb",
                new object[] { new SettingChoice("auto", "自动"), new SettingChoice("4", "4 MiB"), new SettingChoice("16", "16 MiB") });
            ComboAt(hidden, fgCameraMode, 0, 0, 120, "fg_camera_mode", FgCameraModeChoices.Cast<object>().ToArray());
            ComboAt(hidden, optOcclusion, 0, 0, 120, "opt_occlusion", AutoOnOffChoices.Cast<object>().ToArray());
            ComboAt(hidden, nrScale, 0, 0, 120, "nr_scale", NrScaleChoices.Cast<object>().ToArray());
            ComboAt(hidden, nrReuse, 0, 0, 120, "nr_reuse", NrReuseChoices.Cast<object>().ToArray());
            ComboAt(hidden, rdna3LodCrossfade, 0, 0, 120, "rdna3_lod_crossfade", Rdna3LodCrossfadeChoices.Cast<object>().ToArray());
            ComboAt(hidden, aliasTiledAmd, 0, 0, 120, "alias_tiled_amd", AliasTiledAmdChoices.Cast<object>().ToArray());
            ComboAt(hidden, aliasOverlapLimit, 0, 0, 120, "alias_overlap_limit", AliasOverlapLimitChoices.Cast<object>().ToArray());

            DarkToggle[] hiddenToggles = {
                ownedSlab, placedUnmapEvict, recordPool, mvfgInterface, d16DepthBias,
                subrenderTlsCache, rtUpdateCache, stagingGpuUpload, subrenderOrder, asyncGamesave,
                giReflectFix, amdPlainBranches, treeTrace, treeHandoff, gpuProgress, streamTrace,
                neuralRendering, rainFix, giDowngradeFix, waterDisturberOrder, heatHaze, soundThreads,
                pagerDecommit, texKeepHot, earlyDepthRecover, waveUniformOpt, remapReadBackoff,
                xmemRejectSmall2m, rtCompactPrebuilt, sparseRetain, asyncLog
            };
            string[] hiddenToggleKeys = {
                "owned_slab", "placed_unmap_evict", "record_pool", "mvfg_interface", "d16_depth_bias",
                "subrender_tls_cache", "rt_update_cache", "staging_gpu_upload", "subrender_order", "async_gamesave",
                "gi_reflect_fix", "amd_plain_branches", "tree_trace", "tree_handoff", "gpu_progress", "stream_trace",
                "neural_rendering", "rain_fix", "gi_downgrade_fix", "water_disturber_order", "heat_haze", "sound_threads",
                "pager_decommit", "tex_keep_hot", "early_depth_recover", "wave_uniform_opt", "remap_read_backoff",
                "xmem_reject_small_2m", "rt_compact_prebuilt", "sparse_retain", "async_log"
            };
            for (int i = 0; i < hiddenToggles.Length; i++)
            {
                string key = hiddenToggleKeys[i];
                DarkToggle t = hiddenToggles[i];
                t.TabStop = false;
                hidden.Controls.Add(t);
                t.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add(key); MarkUnsaved(); } };
            }

            rtStagePostBuild.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("rt_stage_post_build"); MarkUnsaved(); } };
            driverCacheWarm.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("driver_cache_warm"); MarkUnsaved(); } };
            retireHoldHeaps.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("retire_hold_heaps"); MarkUnsaved(); } };
            recordPriorityLevel.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("record_priority_level"); MarkUnsaved(); } };
            copyEnhancedBarrier.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("copy_enhanced_barrier"); MarkUnsaved(); } };
            dstoragePriority.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dstorage_priority"); MarkUnsaved(); } };
            precompileGuard.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("precompile_guard"); MarkUnsaved(); } };
            treeLodScale.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("tree_lod_scale"); MarkUnsaved(); } };
            treeRequestMargin.TextChanged += delegate { if (!loading) { dirtyOptionKeys.Add("tree_request_margin"); MarkUnsaved(); } };
            dstorageBudget.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dstorage_budget"); MarkUnsaved(); } };
            stagingPoolMb.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("staging_pool_mb"); MarkUnsaved(); } };
            stagingThresholdMb.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("staging_threshold_mb"); MarkUnsaved(); } };
            fgCameraMode.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("fg_camera_mode"); MarkUnsaved(); } };
            optOcclusion.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("opt_occlusion"); MarkUnsaved(); } };
            nrScale.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("nr_scale"); MarkUnsaved(); } };
            nrReuse.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("nr_reuse"); MarkUnsaved(); } };
            rdna3LodCrossfade.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("rdna3_lod_crossfade"); MarkUnsaved(); } };
            aliasTiledAmd.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("alias_tiled_amd"); MarkUnsaved(); } };
            aliasOverlapLimit.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("alias_overlap_limit"); MarkUnsaved(); } };
            foreach (Control c in hidden.Controls)
            {
                c.Visible = false;
                c.TabStop = false;
            }
        }

        void UpdateRunTabs(bool selectLow)
        {
            DarkPopupList.CloseIfOpen();
            int selected = selectLow ? LowSpecTab : Array.FindIndex(runChips, chip => chip.Selected);
            if (selected == LowSpecTab ? !lowSpecToggle.Checked : selected > 1 && !runExpert.Checked) selected = 0;
            for (int i = 0; i < runChips.Length; i++)
            {
                runChips[i].Visible = i == LowSpecTab ? lowSpecToggle.Checked : i < 2 || runExpert.Checked;
                runChips[i].Selected = runPanels[i].Visible = i == selected;
            }
            ReflowWorkspace();
            if (selectLow && layoutReady) runScroll.ScrollY = runPanels[LowSpecTab].Top;
        }

        void SetLowSpecMode(string preference)
        {
            lowSpecMode = preference == "on" || preference == "off" ? preference : "auto";
            bool previous = loading;
            loading = true;
            try
            {
                lowSpecToggle.Checked = lowSpecMode == "on" ||
                    (lowSpecMode == "auto" && CurrentHardwareProfile().Tier != LowSpecTier.None);
            }
            finally { loading = previous; }
            UpdateRunTabs(lowSpecToggle.Checked);
            RefreshLowSpecSummary();
        }

        static string LowSpecTitle(LowSpecTier tier)
        {
            switch (tier)
            {
                case LowSpecTier.ExtremeVram: return "极限兼容 (4–6 GB)";
                case LowSpecTier.BalancedLowVram: return "8 GB 平衡";
                case LowSpecTier.HandheldUma: return "掌机稳帧 (30 FPS)";
                case LowSpecTier.LowRamOrWeakCpu: return "低内存 / 弱核叠加";
                default: return "默认";
            }
        }

        readonly Label lowSummary = new Label();
        readonly Label lowAdvice = new Label();
        readonly List<Control> lowAmdControls = new List<Control>();

        void RefreshLowSpecSummary()
        {
            var hw = CurrentHardwareProfile();
            string gpu = hw.IsUma ? "UMA" : hw.VramGb > 0 ? hw.VramGb + " GB VRAM" : UiLang.T("显存未知", "Unknown VRAM");
            lowSummary.Text = hw.GpuVendor + " " + gpu + "  ·  " + hw.RamGb + " GB RAM  ·  " + hw.CpuTopologyShort
                + "  ·  " + UiLang.T("建议 ", "Suggested ") + UiLang.Tr(LowSpecTitle(hw.Tier));
            lowAdvice.Text = (lowSpecMode == "auto" && lowSpecToggle.Checked
                ? UiLang.T("已根据硬件自动启用低配模式。", "Low-Spec enabled automatically. ") : "")
                + UiLang.T("4 GB 仅尝试兼容，不保证流畅。预览后应用，保留分辨率。", "4 GB may stutter. Preview before applying. Resolution stays unchanged.");
            foreach (Control c in lowAmdControls) c.Visible = hw.IsAmdGpu && !hw.IsUma;
        }

        // Reuse the original controls as the single source of values, custom choices and dirty tracking.
        void LowCombo(Panel panel, string title, int column, int y, DarkComboBox source, bool amd = false)
        {
            var view = new DarkComboBox { Tag = source };
            var label = BuildStackedCombo(panel, title, 12 + 290 * column, y, 268, view, new object[0]);
            if (amd) { lowAmdControls.Add(label); lowAmdControls.Add(view); }
            Action refresh = delegate
            {
                view.Items.Clear();
                view.Items.AddRange(source.Items.ToArray());
                view.SelectedIndex = source.SelectedIndex;
                view.Invalidate();
            };
            refresh();
            source.SelectedIndexChanged += delegate { refresh(); };
            panel.VisibleChanged += delegate { if (panel.Visible) refresh(); };
            view.SelectedIndexChanged += delegate { if (source.SelectedIndex != view.SelectedIndex) source.SelectedIndex = view.SelectedIndex; };
            BindTip(view, () => hints.GetToolTip(source));
        }

        void LowToggle(Panel panel, string title, int column, int y, DarkToggle source, bool amd = false)
        {
            var view = new DarkToggle { Tag = source };
            CheckAt(panel, view, title, 12 + 290 * column, y, 268);
            if (amd) lowAmdControls.Add(view);
            view.Checked = source.Checked;
            source.CheckedChanged += delegate { view.Checked = source.Checked; };
            view.CheckedChanged += delegate { source.Checked = view.Checked; };
            BindTip(view, () => hints.GetToolTip(source));
        }

        void SyncLowRuntime()
        {
            syncingLowSpec = true;
            try
            {
                nearTextureProtect.Checked = GetVal(runtimeValues, "near_texture_protect", "off") == "on";
                LoadOptionCombo(uploadLimit, 3, runtimeValues, "texevents_soft_mb", "256", " MiB");
            }
            finally { syncingLowSpec = false; }
        }

        void SetLowRuntime(string key, string value)
        {
            if (loading || syncingLowSpec) return;
            runtimeValues[key] = value;
            dirtyOptionKeys.Add(key);
            MarkUnsaved();
        }

        void BuildLowSpecPanel(Panel panel)
        {
            PlaceLabel(panel, lowSummary, "", 12, 7, 664, 24, Theme.Accent);
            PlaceLabel(panel, lowAdvice, "", 12, 33, 848, 21, Theme.InkSecondary);
            lowSummary.Font = fontBold;
            lowAdvice.Font = fontSmall;
            ButtonAt(panel, "恢复自动识别", 682, 6, 178, 26, ButtonTone.Secondary, ButtonGlyph.None,
                delegate { SetLowSpecMode("auto"); MarkUnsaved(); }, false);
            int x = 12;
            foreach (var tier in new[] { LowSpecTier.ExtremeVram, LowSpecTier.BalancedLowVram,
                LowSpecTier.HandheldUma, LowSpecTier.LowRamOrWeakCpu })
            {
                LowSpecTier pick = tier;
                var button = ButtonAt(panel, LowSpecTitle(pick), x, 60, 206, 34, ButtonTone.Secondary, ButtonGlyph.None,
                    delegate { PreviewHardwarePlan(HardwareAdaptiveAdvisor.LowSpecPlan(CurrentHardwareProfile(), pick), UiLang.Tr(LowSpecTitle(pick))); }, false);
                button.Font = fontSmall;
                button.Name = "LowSpec" + tier;
                x += 214;
            }
            CheckAt(panel, nearTextureProtect, "近景优先纹理保护", 12, 104, 268);
            BindTip(nearTextureProtect, "默认关闭。仅在显存压力下优先降低远景纹理，尽量保留近景。高配无需开启。",
                "Off by default. Under VRAM pressure, reduce distant texture detail first to protect nearby textures. Unneeded on high-end GPUs.");
            nearTextureProtect.CheckedChanged += delegate { SetLowRuntime("near_texture_protect", nearTextureProtect.Checked ? "on" : "off"); };
            LowToggle(panel, "低内存保护", 1, 104, lowRamGuard);
            LowToggle(panel, "启动预热计算管线", 2, 104, warmCompute);
            LowCombo(panel, "预编译线程", 0, 142, threads);
            LowCombo(panel, "流式暂存", 1, 142, dstorageStaging);
            LowCombo(panel, "纹理常驻预算", 2, 142, keptMips);
            BuildStackedCombo(panel, "上传软限", 12, 206, 268, uploadLimit, new object[] {
                new SettingChoice("128", "128 MiB"), new SettingChoice("256", "256 MiB"), new SettingChoice("512", "512 MiB") });
            uploadLimit.SelectedIndexChanged += delegate { SetLowRuntime("texevents_soft_mb", GetComboValue(uploadLimit, "256")); };
            LowCombo(panel, "CPU 轮询", 1, 206, waitSpin);
            LowCombo(panel, "游戏线程优先级上限", 2, 206, titlePriorityMax);
            LowCombo(panel, "帧节奏模式", 0, 270, framePacing);
            LowCombo(panel, "AMD 显存打包", 1, 270, packCopies, true);
            LowCombo(panel, "纹理池块大小", 2, 270, texBlockMb, true);
            LowToggle(panel, "低显存防掉帧", 0, 340, residencyAliasPool, true);
            lowAmdControls.Add(LabelAt(panel, "小显存 AMD 专用，10 GB 及以上通常保持关闭。",
                302, 340, 558, 44, Theme.InkSecondary));
            RegisterLang(RefreshLowSpecSummary);
        }

        void BuildExpertPanel(Panel graphicsTools)
        {
            var scroll = new DarkScrollPanel(872)
            {
                BackColor = Theme.BgSurface,
                Bounds = new Rectangle(0, 0, 872, 250),
                TabStop = false
            };
            toolsScrollPanel = scroll;
            graphicsTools.Controls.Add(scroll);
            Panel host = scroll.ContentHost;
            int scW = 260;
            int[] sx = { 10, 286, 562 };

            // Row 0: Quick Tools & Preset Utilities
            DarkButton trimBtn = ButtonAt(host, "显存降档", sx[0], 4, 96, 26, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(TrimSettingsToFitVram), false);
            trimBtn.Font = fontSmall;
            DarkButton expTomlBtn = ButtonAt(host, "导出 TOML", sx[0] + 102, 4, 96, 26, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(ExportSettingsToml), false);
            expTomlBtn.Font = fontSmall;
            DarkButton impTomlBtn = ButtonAt(host, "导入 TOML", sx[0] + 204, 4, 96, 26, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(ImportSettingsToml), false);
            impTomlBtn.Font = fontSmall;
            DarkButton lpBtn = ButtonAt(host, "启用大页权限", sx[0] + 306, 4, 110, 26, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(RunEnableLargePages), false);
            lpBtn.Font = fontSmall;
            DarkButton docBtn = ButtonAt(host, "环境诊断", sx[0] + 422, 4, 86, 26, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(() => RunCinderToolDialog("doctor", "环境诊断")), false);
            docBtn.Font = fontSmall;
            DarkButton gpuBtn = ButtonAt(host, "GPU 报告", sx[0] + 514, 4, 86, 26, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(() => RunCinderToolDialog("gpu-report", "GPU 报告")), false);
            gpuBtn.Font = fontSmall;
            DarkButton savBtn = ButtonAt(host, "校验存档", sx[0] + 606, 4, 86, 26, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(() => RunCinderToolDialog("saves --verify", "校验存档")), false);
            savBtn.Font = fontSmall;
            ButtonAt(host, "检查依赖", sx[0] + 698, 4, 118, 26, ButtonTone.Secondary, ButtonGlyph.None, delegate
            {
                string xeStatus = HasXeSrRuntime() ? UiLang.T("XeSS-SR 文件已就绪", "XeSS-SR file present") :
                    UiLang.T("XeSS-SR 缺少 libxess.dll", "Missing libxess.dll for XeSS-SR");
                string fgStatus = HasXeRuntime() ? UiLang.T("XeSS-FG 文件已就绪", "XeSS-FG files present") :
                    UiLang.T("XeSS-FG 缺少 libxess_fg.dll / libxell.dll", "Missing libxess_fg.dll / libxell.dll for XeSS-FG");
                MessageBox.Show(this, xeStatus + Environment.NewLine + fgStatus,
                    UiLang.T("可选图形依赖", "Optional graphics files"), MessageBoxButtons.OK, MessageBoxIcon.Information);
            }, false).Font = fontSmall;

            // Row 1: Console preset, Mip bias, External FSR
            BuildStackedCombo(host, "主机预设底座", sx[0], 38, scW, consolePreset, ConsolePresetChoices.Cast<object>().ToArray());
            BindTip(consolePreset,
                "对应 CINDER_CONSOLE_PRESET（零着色器缓存重建）。与首页「运行模式 (Series S/X)」不同：它不改虚拟主机内存池与硬件环境，只切换游戏内置 presets.zmt 原厂画质底盘（Series S / X / PS5 / PS5 Pro）。凡是 F10 / settings.ini 中留为 default 的项才会继承此底座。",
                "Maps to CINDER_CONSOLE_PRESET (zero shader cache rebuild). Unlike Console Mode (Series S/X), it keeps virtual memory pools intact and only switches the native presets.zmt picture base (Series S / X / PS5 / PS5 Pro). Only settings left at 'default' in F10/settings.ini inherit this base.");
            consolePreset.SelectedIndexChanged += delegate
            {
                if (!loading) { dirtyOptionKeys.Add("console_preset"); MarkUnsaved(); UpdateLivePipelinePreview(); }
            };
            BuildStackedCombo(host, "纹理 Mip 偏移", sx[1], 38, scW, mipBias, MipBiasChoices.Cast<object>().ToArray());
            mipBias.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("mip_bias"); MarkUnsaved(); } };
            BuildStackedTextBox(host, "外置 FSR / 帧生成", sx[2], 38, scW - 72, fsrCustomPathBox, "预检或恢复官方 FSR");
            fsrCustomPath.TextChanged += delegate {
                if (loading) return;
                dirtyOptionKeys.Add("fsr_custom_path");
                runtimeValues["fsr_disable_custom"] = string.IsNullOrWhiteSpace(fsrCustomPath.Text) ? "on" : "off";
                dirtyOptionKeys.Add("fsr_disable_custom");
                MarkUnsaved();
            };
            DarkButton browseFsrBtn = ButtonAt(host, "预检…", sx[2] + scW - 66, 56, 66, 28, ButtonTone.Secondary, ButtonGlyph.None, () => RunAction(ExternalFsrOptions), false);
            browseFsrBtn.Font = fontSmall;

            // Row 2: Anisotropy, VRAM Reserve, Clean Shadows
            BuildStackedCombo(host, "各向异性过滤", sx[0], 98, scW, anisotropy, UiLang.Choices("默认", "关闭", "2×", "4×", "8×", "16×"));
            BindTip(anisotropy, "对应 options.ini 的 anisotropy。默认跟随 F10，其他值在下次启动时覆盖 F10。",
                "Sets anisotropy in options.ini. Default follows F10. Other choices override F10 on the next start.");
            anisotropy.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("anisotropy"); MarkUnsaved(); } };

            BuildStackedCombo(host, "显存安全预留", sx[1], 98, scW, vramReserve, VramReserveChoices.Cast<object>().ToArray());
            BindTip(vramReserve, "auto 根据物理显存容量判断（< 10 GiB 时自动开启安全预留）。", "auto checks physical VRAM (< 10 GiB enables safety reserve).");
            vramReserve.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("vram_reserve"); MarkUnsaved(); } };

            BuildStackedCombo(host, "阴影防块状保护", sx[2], 98, scW, cleanShadows, CleanShadowsChoices.Cast<object>().ToArray());
            cleanShadows.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("clean_shadows"); MarkUnsaved(); UpdateLivePipelinePreview(); } };

            // Row 3: AMD Shader Math & Large Pages
            BuildStackedCombo(host, "AMD 快速浮点 (Fast-FP)", sx[0], 158, scW, amdFastFp, UiLang.Choices("自动（AMD 安全 0x19）", "安全模式 (0x19)", "完整模式 (0x1f 试验)", "关闭 (0)"));
            BindTip(amdFastFp, "RX 6000、RX 7000、RX 9000 都建议先用「自动」或「安全模式 (0x19)」。改动会触发着色器重译；出现天空或水面闪点可改为「关闭」。",
                "Start with Auto or Safe (0x19) on RX 6000/7000/9000. Changes trigger shader retranslation; switch Off if sky or water sparkles appear.");
            amdFastFp.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("amd_fast_fp"); MarkUnsaved(); } };

            BuildStackedCombo(host, "AMD 原生半精度 (FP16)", sx[1], 158, scW, nativeFp16, UiLang.Choices("自动（设备探针 + 精确 RNE）", "强制精确 RNE (on)", "极速模式 (fast)", "关闭 (0)"));
            BindTip(nativeFp16, "RX 6000/7000/9000 建议使用「自动」，由设备探针判断是否启用原生 FP16 与精确 RNE 舍入；改动会触发着色器重译。",
                "Use Auto on RX 6000/7000/9000 so the device probe selects safe native FP16 with exact RNE rounding. Changes trigger shader retranslation.");
            nativeFp16.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("native_fp16"); MarkUnsaved(); } };

            BuildStackedCombo(host, "2 MB 大页（实验）", sx[2], 158, scW, largePages, LargePagesChoices.Cast<object>().ToArray());
            BindTip(largePages, "关：强制禁用 2 MB 大页并隔离父进程环境变量。自动：仅在已授予「锁定内存页」权限时启用。开：强制尝试使用大页，无权限或失败时自动回退普通页。",
                "Off: disables 2 MB large pages and clears inherited env vars. Auto: enables only when Lock pages in memory is granted. On: attempts large pages and falls back to normal pages if unavailable.");
            largePages.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("large_pages"); MarkUnsaved(); } };

            bool amd = HardwareInfo.IsAmd(detectedGpuName);
            int nextY = 222;
            if (!amd)
            {
                BuildStackedCombo(host, "DLSS 模型预设", sx[0], 218, scW, dlssPreset, DlssPresetChoices.Cast<object>().ToArray());
                BuildStackedCombo(host, "DLSS 偏置遮罩", sx[1], 218, scW, dlssBiasMask, DlssBiasMaskChoices.Cast<object>().ToArray());
                BindTip(dlssBiasMask, "fallback 合成遮罩仅对光线重建 (RR) 生效，超分 (SR) 不可用。", "Fallback bias mask applies to Ray Reconstruction (RR) only; unavailable on Super Resolution (SR).");
                BuildStackedCombo(host, "MFG 解锁器", sx[2], 218, scW, mfgUnlocker, AutoOnOffChoices.Cast<object>().ToArray());
                nextY = 282;
            }
            else
            {
                ComboAt(hiddenOptionHost, dlssPreset, 0, 0, 120, "dlss_preset", DlssPresetChoices.Cast<object>().ToArray());
                ComboAt(hiddenOptionHost, dlssBiasMask, 0, 0, 120, "dlss_bias_mask", DlssBiasMaskChoices.Cast<object>().ToArray());
                ComboAt(hiddenOptionHost, mfgUnlocker, 0, 0, 120, "mfg_unlocker", AutoOnOffChoices.Cast<object>().ToArray());
                dlssPreset.TabStop = dlssBiasMask.TabStop = mfgUnlocker.TabStop = false;
            }
            dlssPreset.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dlss_preset"); MarkUnsaved(); } };
            dlssBiasMask.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("dlss_bias_mask"); MarkUnsaved(); } };
            mfgUnlocker.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("mfg_unlocker"); MarkUnsaved(); } };

            // Section: Stability, Visuals & Compatibility
            AddDivider(host, 10, nextY, 816);
            LabelAt(host, "稳定性与兼容性", 10, nextY + 8, 816, 20, Theme.InkPrimary).Font = fontBold;

            BuildStackedCombo(host, "线缆关闭保守光栅 (PSO)", sx[0], nextY + 34, scW, rdna3WireNoConservative, Rdna3WireNoConservativeChoices.Cast<object>().ToArray());
            BindTip(rdna3WireNoConservative,
                "对应 CINDER_RDNA3_WIRE_NO_CONSERVATIVE（会触发 PSO 缓存重建）。仅对 RDNA 3（RX 7000）线缆网格管线关闭保守光栅以防挂起，硬件自适应在 RDNA 3 上默认选 auto。",
                "Maps to CINDER_RDNA3_WIRE_NO_CONSERVATIVE (triggers PSO cache rebuild). Disables conservative rasterization on RDNA 3 (RX 7000) wire mesh pipelines to prevent hangs; auto-selected on RDNA 3.");
            rdna3WireNoConservative.SelectedIndexChanged += delegate { if (!loading) { dirtyOptionKeys.Add("rdna3_wire_no_conservative"); MarkUnsaved(); } };

            CheckAt(host, cableAa, "电缆抗锯齿（实验）", sx[2], nextY + 52, scW);
            cableAa.Height = 24;
            BindTip(cableAa, "仅放大渲染时按输出/渲染高度补偿主视角细线覆盖。只匹配四个已登记管线，默认关闭，可能触发局部着色器重编。", "Upscaled rendering only. Scales main-camera cable coverage by output/render height for four registered pipelines. Off by default and may rebuild those shaders.");
            cableAa.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("cable_aa"); MarkUnsaved(); } };

            CheckAt(host, retailGuards, "零售版稳定性保护（实验）", sx[0], nextY + 94, scW);
            retailGuards.Height = 24;
            BindTip(retailGuards, "仅限已验证的 1.0.2.1 版本。按签名安装保护，遇到新崩溃时请先关闭。", "Verified retail 1.0.2.1 only. Installs signature-checked guards. Disable first if a new crash occurs.");
            retailGuards.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("retail_guards"); MarkUnsaved(); } };

            CheckAt(host, noMods, "停用 Mod 目录和训练器", sx[1], nextY + 94, scW);
            noMods.Height = 24;
            BindTip(noMods, "停止扫描 Cinder 的 Mod 目录并停用训练器交互。保留文件和用户脚本。", "Skip Cinder mod folders and trainer integration. Files and user scripts stay in place.");
            noMods.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("no_mods"); MarkUnsaved(); } };

            CheckAt(host, padAwake, "手柄操作防息屏", sx[2], nextY + 94, scW);
            padAwake.Height = 24;
            BindTip(padAwake, "仅在前台操作手柄时刷新显示器空闲计时，不修改系统电源计划。", "Reset the display idle timer on foreground pad input. Leaves power plans unchanged.");
            padAwake.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("pad_awake"); MarkUnsaved(); } };

            foreach (Control child in host.Controls)
                if (child.TabStop) child.Enter += (sender, args) => scroll.BringRowIntoView((Control)sender);
            scroll.ContentHeight = nextY + 132;
        }

        static string EscapeTomlString(string s)
        {
            if (string.IsNullOrEmpty(s)) return "";
            var sb = new StringBuilder(s.Length + 8);
            for (int i = 0; i < s.Length; i++)
            {
                char c = s[i];
                if (c == '\\') sb.Append("\\\\");
                else if (c == '"') sb.Append("\\\"");
                else if (c == '\r') sb.Append("\\r");
                else if (c == '\n') sb.Append("\\n");
                else if (c == '\t') sb.Append("\\t");
                else sb.Append(c);
            }
            return sb.ToString();
        }

        static bool TryParseTomlValue(string raw, out string value, out string error)
        {
            value = "";
            error = null;
            if (raw == null) { error = "empty value"; return false; }
            int i = 0;
            int n = raw.Length;
            while (i < n && (raw[i] == ' ' || raw[i] == '\t')) i++;
            if (i >= n) { error = "empty value"; return false; }

            char first = raw[i];
            if (first == '"')
            {
                var sb = new StringBuilder();
                i++;
                bool closed = false;
                while (i < n)
                {
                    char c = raw[i++];
                    if (c == '\\')
                    {
                        if (i >= n) { error = "unterminated escape sequence"; return false; }
                        char esc = raw[i++];
                        if (esc == '\\') sb.Append('\\');
                        else if (esc == '"') sb.Append('"');
                        else if (esc == 'n') sb.Append('\n');
                        else if (esc == 'r') sb.Append('\r');
                        else if (esc == 't') sb.Append('\t');
                        else { error = "unsupported escape sequence \\" + esc; return false; }
                    }
                    else if (c == '"')
                    {
                        closed = true;
                        break;
                    }
                    else
                    {
                        sb.Append(c);
                    }
                }
                if (!closed) { error = "unterminated double-quoted string"; return false; }
                while (i < n && (raw[i] == ' ' || raw[i] == '\t')) i++;
                if (i < n && raw[i] != '#') { error = "unexpected trailing characters after string"; return false; }
                value = sb.ToString();
                return true;
            }
            if (first == '\'')
            {
                i++;
                int end = raw.IndexOf('\'', i);
                if (end < 0) { error = "unterminated literal string"; return false; }
                string lit = raw.Substring(i, end - i);
                i = end + 1;
                while (i < n && (raw[i] == ' ' || raw[i] == '\t')) i++;
                if (i < n && raw[i] != '#') { error = "unexpected trailing characters after literal string"; return false; }
                value = lit;
                return true;
            }

            // Unquoted token: strip trailing # comment
            int hash = raw.IndexOf('#', i);
            string token = (hash >= 0 ? raw.Substring(i, hash - i) : raw.Substring(i)).Trim();
            if (token.Length == 0) { error = "empty value"; return false; }
            if (token == "true") { value = "on"; return true; }
            if (token == "false") { value = "off"; return true; }
            double num;
            if (double.TryParse(token, NumberStyles.Float, CultureInfo.InvariantCulture, out num)
                && !double.IsNaN(num) && !double.IsInfinity(num))
            {
                value = token;
                return true;
            }
            error = "invalid bare TOML value '" + token + "'";
            return false;
        }

        void ApplyOptionValues(Dictionary<string, string> opt, bool markDirty)
        {
            string val;
            if (opt.TryGetValue("stream_budget", out val)) { budget.Text = val; if (markDirty) dirtyOptionKeys.Add("stream_budget"); }
            if (opt.TryGetValue("card_budget", out val)) { cardBudget.Text = val; if (markDirty) dirtyOptionKeys.Add("card_budget"); }
            if (opt.TryGetValue("input", out val)) { input.SelectedIndex = Math.Max(0, Array.IndexOf(InputValues, val.ToLowerInvariant())); if (markDirty) dirtyOptionKeys.Add("input"); }
            if (opt.TryGetValue("prompts", out val)) { prompts.SelectedIndex = Math.Max(0, Array.IndexOf(PromptValues, val.ToLowerInvariant())); if (markDirty) dirtyOptionKeys.Add("prompts"); }
            if (opt.TryGetValue("preload_threads", out val))
            {
                if (val.Equals("default", StringComparison.OrdinalIgnoreCase)) threads.SelectedIndex = 0;
                else { threads.SelectedItem = val; if (threads.SelectedIndex < 0) threads.SelectedIndex = 0; }
                if (markDirty) dirtyOptionKeys.Add("preload_threads");
            }
            if (opt.TryGetValue("gpu_queue", out val)) { gpuQueue.SelectedIndex = Math.Max(0, Array.IndexOf(QueueValues, val.ToLowerInvariant())); if (markDirty) dirtyOptionKeys.Add("gpu_queue"); }
            if (opt.TryGetValue("cpu_priority", out val)) { cpuPriority.SelectedIndex = Math.Max(0, Array.IndexOf(CpuPriorityValues, val.ToLowerInvariant())); if (markDirty) dirtyOptionKeys.Add("cpu_priority"); }
            if (opt.TryGetValue("display_mode", out val)) { displayMode.SelectedIndex = Math.Max(0, Array.IndexOf(DisplayModeValues, val.ToLowerInvariant())); if (markDirty) dirtyOptionKeys.Add("display_mode"); }
            if (opt.TryGetValue("fsr_fg_version", out val)) { LoadOptionCombo(fsrFgVersion, 2, opt, "fsr_fg_version", "default"); if (markDirty) dirtyOptionKeys.Add("fsr_fg_version"); }
            if (opt.TryGetValue("fsr_proxy", out val)) { fsrProxy.Checked = val.Trim().Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("fsr_proxy"); }
            if (opt.TryGetValue("low_ram_guard", out val)) { lowRamGuard.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("low_ram_guard"); }
            if (opt.TryGetValue("frame_pacing", out val))
            {
                int fpIdx = Array.IndexOf(FramePacingValues, val.Trim().ToLowerInvariant());
                framePacing.SelectedIndex = fpIdx >= 0 ? fpIdx : 0;
                if (markDirty) { dirtyOptionKeys.Add("frame_pacing"); dirtyOptionKeys.Add("even_pacing"); }
            }
            else if (opt.TryGetValue("even_pacing", out val))
            {
                framePacing.SelectedIndex = val.Equals("off", StringComparison.OrdinalIgnoreCase) ? 2 : 0;
                if (markDirty) { dirtyOptionKeys.Add("frame_pacing"); dirtyOptionKeys.Add("even_pacing"); }
            }
            if (opt.TryGetValue("swapchain_buffers", out val)) { int idx = Array.IndexOf(SwapchainBufferValues, val.Trim()); swapchainBuffers.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("swapchain_buffers"); }
            if (opt.TryGetValue("xefg_mult", out val)) { int idx = Array.IndexOf(XefgMultValues, val.Trim()); xefgMult.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("xefg_mult"); }
            if (opt.TryGetValue("xefg_unlock", out val)) { xefgUnlock.Checked = xefgMult.SelectedIndex > 0 && val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("xefg_unlock"); }
            if (opt.TryGetValue("xefg_pacing", out val)) { xefgPacing.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("xefg_pacing"); }
            if (opt.ContainsKey("xefg_mult") || opt.ContainsKey("xefg_unlock")) ApplyXeFgControlState();
            if (opt.TryGetValue("anisotropy", out val))
            {
                string af = val.ToLowerInvariant();
                if (Array.IndexOf(AnisotropyValues, af + "x") >= 0) af += "x";
                anisotropy.SelectedIndex = Math.Max(0, Array.IndexOf(AnisotropyValues, af));
                if (markDirty) dirtyOptionKeys.Add("anisotropy");
            }
            if (opt.TryGetValue("fsr_version", out val)) { int idx = Array.IndexOf(FsrVersionValues, val.Trim().ToLowerInvariant()); fsrVersion.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("fsr_version"); }
            if (opt.TryGetValue("rt_stage_post_build", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.Trim().ToLowerInvariant()); rtStagePostBuild.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("rt_stage_post_build"); }
            if (opt.TryGetValue("placed_unmap_evict", out val)) { placedUnmapEvict.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("placed_unmap_evict"); }
            if (opt.TryGetValue("record_pool", out val)) { recordPool.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("record_pool"); }
            if (opt.TryGetValue("d16_depth_bias", out val)) { d16DepthBias.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("d16_depth_bias"); }
            if (opt.TryGetValue("mvfg_interface", out val)) { mvfgInterface.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("mvfg_interface"); }
            if (opt.TryGetValue("driver_cache_warm", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.Trim().ToLowerInvariant()); driverCacheWarm.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("driver_cache_warm"); }
            if (opt.TryGetValue("crash_dump", out val)) { crashDump.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("crash_dump"); }
            if (opt.TryGetValue("physical_keys", out val)) { physicalKeys.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); SetPhysicalKeys(physicalKeys.Checked); if (markDirty) dirtyOptionKeys.Add("physical_keys"); }
            if (opt.TryGetValue("pause_menu", out val)) { pauseMenu.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("pause_menu"); }
            if (opt.TryGetValue("large_pages", out val)) { LoadOptionCombo(largePages, LargePagesChoices.Length, opt, "large_pages", "off"); if (markDirty) dirtyOptionKeys.Add("large_pages"); }
            if (opt.TryGetValue("d3d12_dred", out val)) { d3d12Dred.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("d3d12_dred"); }
            if (opt.TryGetValue("pack_copies", out val)) { LoadOptionCombo(packCopies, 3, opt, "pack_copies", "off"); if (markDirty) dirtyOptionKeys.Add("pack_copies"); }
            if (opt.TryGetValue("owned_slab", out val)) { ownedSlab.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("owned_slab"); }
            if (opt.TryGetValue("session_watch", out val)) { sessionWatch.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("session_watch"); }
            if (opt.TryGetValue("residency_alias_pool", out val)) { residencyAliasPool.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("residency_alias_pool"); }
            if (opt.ContainsKey("pipeline_wait_ms") || opt.ContainsKey("keep_world_load"))
            {
                LoadPipelineGuard(opt, markDirty);
            }
            if (opt.TryGetValue("audio_lock", out val)) { audioLock.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("audio_lock"); }
            if (opt.TryGetValue("wait_spin_us", out val)) { LoadOptionCombo(waitSpin, 3, opt, "wait_spin_us", "50", " µs"); if (markDirty) dirtyOptionKeys.Add("wait_spin_us"); }
            if (opt.TryGetValue("dstorage_staging_mb", out val)) { LoadOptionCombo(dstorageStaging, 3, opt, "dstorage_staging_mb", "128", " MiB"); if (markDirty) dirtyOptionKeys.Add("dstorage_staging_mb"); }
            if (opt.TryGetValue("kept_mips_mb", out val)) { LoadOptionCombo(keptMips, KeptMipsChoices.Length, opt, "kept_mips_mb", "default", " MiB"); if (markDirty) dirtyOptionKeys.Add("kept_mips_mb"); }
            if (opt.TryGetValue("hide_pipeline_banner", out val)) { hidePipelineBanner.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("hide_pipeline_banner"); }
            if (opt.TryGetValue("record_priority_level", out val)) { int idx = Array.IndexOf(RecordPriorityLevelValues, val.ToLowerInvariant()); recordPriorityLevel.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("record_priority_level"); }
            if (opt.TryGetValue("copy_enhanced_barrier", out val)) { int idx = Array.IndexOf(CopyEnhancedBarrierValues, val.ToLowerInvariant()); copyEnhancedBarrier.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("copy_enhanced_barrier"); }
            if (opt.TryGetValue("amd_fast_fp", out val)) { int idx = Array.IndexOf(AmdFastFpValues, val.ToLowerInvariant()); amdFastFp.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("amd_fast_fp"); }
            if (opt.TryGetValue("native_fp16", out val)) { int idx = Array.IndexOf(NativeFp16Values, val.ToLowerInvariant()); nativeFp16.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("native_fp16"); }
            if (opt.TryGetValue("retire_hold_heaps", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); retireHoldHeaps.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("retire_hold_heaps"); }
            if (opt.TryGetValue("dstorage_priority", out val)) { int idx = Array.IndexOf(DstoragePriorityValues, val.ToLowerInvariant()); dstoragePriority.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dstorage_priority"); }
            if (opt.TryGetValue("subrender_tls_cache", out val)) { subrenderTlsCache.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("subrender_tls_cache"); }
            if (opt.TryGetValue("rt_update_cache", out val)) { rtUpdateCache.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("rt_update_cache"); }
            if (opt.TryGetValue("staging_gpu_upload", out val)) { stagingGpuUpload.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("staging_gpu_upload"); }
            if (opt.TryGetValue("subrender_order", out val)) { subrenderOrder.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("subrender_order"); }
            if (opt.TryGetValue("async_gamesave", out val)) { asyncGamesave.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("async_gamesave"); }
            if (opt.TryGetValue("warm_compute", out val)) { warmCompute.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("warm_compute"); }
            if (opt.TryGetValue("gi_reflect_fix", out val)) { giReflectFix.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("gi_reflect_fix"); }
            if (opt.TryGetValue("amd_plain_branches", out val)) { amdPlainBranches.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("amd_plain_branches"); }
            if (opt.TryGetValue("dualsense_bluetooth", out val))
            {
                SetComboByValue(dualsenseBluetooth, val);
                if (markDirty) dirtyOptionKeys.Add("dualsense_bluetooth");
            }
            if (opt.TryGetValue("dualsense_triggers", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); dualsenseTriggers.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_triggers"); }
            if (opt.TryGetValue("dualsense_trigger_style", out val)) { int idx = Array.IndexOf(DualSenseTriggerStyleValues, val.ToLowerInvariant()); dualsenseTriggerStyle.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_trigger_style"); }
            if (opt.TryGetValue("dualsense_haptics", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); dualsenseHaptics.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_haptics"); }
            if (opt.TryGetValue("dualsense_speaker", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); dualsenseSpeaker.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_speaker"); }
            if (opt.TryGetValue("dualsense_speaker_db", out val)) { int idx = Array.IndexOf(DualSenseSpeakerDbValues, val.ToLowerInvariant()); dualsenseSpeakerDb.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_speaker_db"); }
            if (opt.TryGetValue("dualsense_police_radio", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); dualsensePoliceRadio.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_police_radio"); }
            if (opt.TryGetValue("dualsense_lowpass", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); dualsenseLowpass.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_lowpass"); }
            if (opt.TryGetValue("dualsense_speed_limiter", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); dualsenseSpeedLimiter.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_speed_limiter"); }
            if (opt.TryGetValue("dualsense_trigger_l2", out val)) { int idx = Array.IndexOf(DualSenseSideIntensityValues, val.ToLowerInvariant()); dualsenseTriggerL2.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_trigger_l2"); }
            if (opt.TryGetValue("dualsense_trigger_r2", out val)) { int idx = Array.IndexOf(DualSenseSideIntensityValues, val.ToLowerInvariant()); dualsenseTriggerR2.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("dualsense_trigger_r2"); }
            if (opt.TryGetValue("tree_trace", out val)) { treeTrace.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("tree_trace"); }
            if (opt.TryGetValue("tree_handoff", out val)) { treeHandoff.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("tree_handoff"); }
            if (opt.TryGetValue("gpu_progress", out val)) { gpuProgress.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("gpu_progress"); }
            if (opt.TryGetValue("stream_trace", out val)) { streamTrace.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("stream_trace"); }
            if (opt.TryGetValue("precompile_guard", out val)) { int idx = Array.IndexOf(AutoOnOffValues, val.ToLowerInvariant()); precompileGuard.SelectedIndex = idx >= 0 ? idx : 0; if (markDirty) dirtyOptionKeys.Add("precompile_guard"); }
            if (opt.TryGetValue("tree_lod_scale", out val)) { LoadOptionCombo(treeLodScale, 10, opt, "tree_lod_scale", "1"); if (markDirty) dirtyOptionKeys.Add("tree_lod_scale"); }
            if (opt.TryGetValue("tree_request_margin", out val)) { treeRequestMargin.Text = val; if (markDirty) dirtyOptionKeys.Add("tree_request_margin"); }
            if (opt.TryGetValue("dstorage_budget", out val)) { LoadOptionCombo(dstorageBudget, 3, opt, "dstorage_budget", "auto"); if (markDirty) dirtyOptionKeys.Add("dstorage_budget"); }
            if (opt.TryGetValue("staging_pool_mb", out val)) { LoadOptionCombo(stagingPoolMb, 3, opt, "staging_pool_mb", "auto"); if (markDirty) dirtyOptionKeys.Add("staging_pool_mb"); }
            if (opt.TryGetValue("staging_threshold_mb", out val)) { LoadOptionCombo(stagingThresholdMb, 3, opt, "staging_threshold_mb", "auto"); if (markDirty) dirtyOptionKeys.Add("staging_threshold_mb"); }
            if (opt.TryGetValue("console_preset", out val)) { LoadOptionCombo(consolePreset, ConsolePresetChoices.Length, opt, "console_preset", "default"); if (markDirty) dirtyOptionKeys.Add("console_preset"); }
            if (opt.TryGetValue("rain_fix", out val)) { rainFix.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("rain_fix"); }
            if (opt.TryGetValue("gi_downgrade_fix", out val)) { giDowngradeFix.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("gi_downgrade_fix"); }
            if (opt.TryGetValue("water_disturber_order", out val)) { waterDisturberOrder.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("water_disturber_order"); }
            if (opt.TryGetValue("heat_haze", out val)) { heatHaze.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("heat_haze"); }
            if (opt.TryGetValue("opt_occlusion", out val)) { LoadOptionCombo(optOcclusion, AutoOnOffChoices.Length, opt, "opt_occlusion", "auto"); if (markDirty) dirtyOptionKeys.Add("opt_occlusion"); }
            if (opt.TryGetValue("sound_threads", out val)) { soundThreads.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("sound_threads"); }
            if (opt.TryGetValue("mip_bias", out val)) { LoadOptionCombo(mipBias, MipBiasChoices.Length, opt, "mip_bias", "auto-soft"); if (markDirty) dirtyOptionKeys.Add("mip_bias"); }
            foreach (string key in RuntimeKeys)
                if (opt.TryGetValue(key,out val)) {
                    runtimeValues[key] = val.Trim().ToLowerInvariant();
                    if (markDirty) dirtyOptionKeys.Add(key);
                }
            SyncLowRuntime();
            if (opt.TryGetValue("fsr_custom_path", out val)) { fsrCustomPath.Text = (val ?? "").Trim(); if (markDirty) dirtyOptionKeys.Add("fsr_custom_path"); }
            if (opt.TryGetValue("dlss_preset", out val)) { LoadOptionCombo(dlssPreset, DlssPresetChoices.Length, opt, "dlss_preset", "auto"); if (markDirty) dirtyOptionKeys.Add("dlss_preset"); }
            if (opt.TryGetValue("dlss_bias_mask", out val)) { LoadOptionCombo(dlssBiasMask, DlssBiasMaskChoices.Length, opt, "dlss_bias_mask", "auto"); if (markDirty) dirtyOptionKeys.Add("dlss_bias_mask"); }
            if (opt.TryGetValue("fg_camera_mode", out val)) { LoadOptionCombo(fgCameraMode, FgCameraModeChoices.Length, opt, "fg_camera_mode", "real"); if (markDirty) dirtyOptionKeys.Add("fg_camera_mode"); }
            if (opt.TryGetValue("mfg_unlocker", out val)) { LoadOptionCombo(mfgUnlocker, AutoOnOffChoices.Length, opt, "mfg_unlocker", "auto"); if (markDirty) dirtyOptionKeys.Add("mfg_unlocker"); }
            if (opt.TryGetValue("fg_backend", out val)) { LoadOptionCombo(fgBackend, FgBackendChoices.Length, opt, "fg_backend", "auto"); if (markDirty) dirtyOptionKeys.Add("fg_backend"); }
            if (opt.TryGetValue("neural_rendering", out val)) { neuralRendering.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("neural_rendering"); }
            if (opt.TryGetValue("nr_scale", out val)) { LoadOptionCombo(nrScale, NrScaleChoices.Length, opt, "nr_scale", "1.0"); if (markDirty) dirtyOptionKeys.Add("nr_scale"); }
            if (opt.TryGetValue("nr_reuse", out val)) { LoadOptionCombo(nrReuse, NrReuseChoices.Length, opt, "nr_reuse", "0"); if (markDirty) dirtyOptionKeys.Add("nr_reuse"); }
            if (opt.TryGetValue("pager_decommit", out val)) { pagerDecommit.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("pager_decommit"); }
            if (opt.TryGetValue("tex_keep_hot", out val)) { texKeepHot.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("tex_keep_hot"); }
            if (opt.TryGetValue("vram_reserve", out val)) { LoadOptionCombo(vramReserve, VramReserveChoices.Length, opt, "vram_reserve", "auto"); if (markDirty) dirtyOptionKeys.Add("vram_reserve"); }
            if (opt.TryGetValue("clean_shadows", out val)) { LoadOptionCombo(cleanShadows, CleanShadowsChoices.Length, opt, "clean_shadows", "auto"); if (markDirty) dirtyOptionKeys.Add("clean_shadows"); }
            if (opt.TryGetValue("frame_latency", out val)) { LoadOptionCombo(frameLatency, FrameLatencyChoices.Length, opt, "frame_latency", "default"); if (markDirty) dirtyOptionKeys.Add("frame_latency"); }
            if (opt.TryGetValue("early_depth_recover", out val)) { earlyDepthRecover.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("early_depth_recover"); }
            if (opt.TryGetValue("wave_uniform_opt", out val)) { waveUniformOpt.Checked = !val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("wave_uniform_opt"); }
            if (opt.TryGetValue("title_priority_max", out val)) { LoadOptionCombo(titlePriorityMax, TitlePriorityMaxChoices.Length, opt, "title_priority_max", "off"); if (markDirty) dirtyOptionKeys.Add("title_priority_max"); }
            if (opt.TryGetValue("remap_read_backoff", out val)) { remapReadBackoff.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("remap_read_backoff"); }
            if (opt.TryGetValue("xmem_reject_small_2m", out val)) { xmemRejectSmall2m.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("xmem_reject_small_2m"); }
            if (opt.TryGetValue("rdna3_wire_no_conservative", out val)) { LoadOptionCombo(rdna3WireNoConservative, Rdna3WireNoConservativeChoices.Length, opt, "rdna3_wire_no_conservative", "off"); if (markDirty) dirtyOptionKeys.Add("rdna3_wire_no_conservative"); }
            if (opt.TryGetValue("rdna3_lod_crossfade", out val)) { LoadOptionCombo(rdna3LodCrossfade, Rdna3LodCrossfadeChoices.Length, opt, "rdna3_lod_crossfade", "off"); if (markDirty) dirtyOptionKeys.Add("rdna3_lod_crossfade"); }
            if (opt.TryGetValue("tex_block_mb", out val)) { LoadOptionCombo(texBlockMb, TexBlockMbChoices.Length, opt, "tex_block_mb", "default"); if (markDirty) dirtyOptionKeys.Add("tex_block_mb"); }
            if (opt.TryGetValue("sparse_retain", out val)) { sparseRetain.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("sparse_retain"); }
            if (opt.TryGetValue("async_log", out val)) { asyncLog.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("async_log"); }
            if (opt.TryGetValue("gpu_pools", out val)) { optGpuPools.Checked = val.Equals("auto", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("gpu_pools"); }
            if (opt.TryGetValue("rt_reflections", out val)) { optRtReflections.Checked = val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("rt_reflections"); }
            if (opt.TryGetValue("rt_lighting", out val)) { optRtLighting.Checked = val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("rt_lighting"); }
            if (opt.TryGetValue("rt_shadows", out val)) { optRtShadows.Checked = val.Equals("off", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("rt_shadows"); }
            if (opt.TryGetValue("sun_atlas", out val)) { optSunAtlas.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("sun_atlas"); }
            if (opt.TryGetValue("cable_aa", out val)) { cableAa.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("cable_aa"); }
            if (opt.TryGetValue("key_pedals", out val)) { keyPedals.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("key_pedals"); }
            if (opt.TryGetValue("pad_awake", out val)) { padAwake.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("pad_awake"); }
            if (opt.TryGetValue("retail_guards", out val)) { retailGuards.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("retail_guards"); }
            if (opt.TryGetValue("no_mods", out val)) { noMods.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("no_mods"); }
            if (opt.ContainsKey("pad_disconnect") || opt.ContainsKey("drop_pause")) { padDisconnect.SelectedIndex = DisconnectIndex(opt); if (markDirty) dirtyOptionKeys.Add("pad_disconnect"); }
            if (opt.TryGetValue("rt_compact_prebuilt", out val)) { rtCompactPrebuilt.Checked = val.Equals("on", StringComparison.OrdinalIgnoreCase); if (markDirty) dirtyOptionKeys.Add("rt_compact_prebuilt"); }
            if (opt.TryGetValue("alias_tiled_amd", out val)) { LoadOptionCombo(aliasTiledAmd, AliasTiledAmdChoices.Length, opt, "alias_tiled_amd", "off"); if (markDirty) dirtyOptionKeys.Add("alias_tiled_amd"); }
            if (opt.TryGetValue("alias_overlap_limit", out val)) { LoadOptionCombo(aliasOverlapLimit, AliasOverlapLimitChoices.Length, opt, "alias_overlap_limit", "default"); if (markDirty) dirtyOptionKeys.Add("alias_overlap_limit"); }
        }

        static string RuntimeDefault(string key)
        {
            switch (key)
            {
                case "smh_opt": case "rdna_opt": case "fg_cap_low_latency": case "background_quiet":
                case "pad_auto_switch": case "ps_mute_menu": case "photo_hdr_copy": return "on";
                case "texevents_soft_mb": return "256";
                case "fg_car_fix": case "fg_edge_fix": return "stock";
                default: return "off";
            }
        }

        static string RecoveryValue(string key)
        {
            if (key == "fsr_custom_path") return "";
            if (key == "fsr_disable_custom") return "on";
            string value = RuntimeDefault(key);
            return value == "on" ? "off" : value;
        }

        static bool CheckExternalFsr(string path)
        {
            string invalid = UiLang.T("请选择本机绝对路径。拒绝路径穿越、重解析点、缺失或空组件。",
                "Select a local absolute path. Traversal, reparse points, missing or empty components are refused.");
            if (!Regex.IsMatch(path, @"^[A-Za-z]:[\\/]") || Regex.IsMatch(path, @"[\x00-\x1f]|[. ]([\\/]|$)") ||
                path.Substring(2).Contains(":")) throw new InvalidOperationException(invalid);
            for (var d = new DirectoryInfo(path); d != null; d = d.Parent)
                if (!d.Exists || (d.Attributes & FileAttributes.ReparsePoint)!=0) throw new InvalidOperationException(invalid);
            foreach (string component in new[] {"loader","upscaler","framegeneration"}) {
                var f = new FileInfo(Path.Combine(path,"amd_fidelityfx_"+component+"_dx12.dll"));
                if (!f.Exists || f.Length==0 || (f.Attributes & FileAttributes.ReparsePoint)!=0)
                    throw new InvalidOperationException(invalid + " " + f.Name);
            }
            string proxy = Path.Combine(path,"rdna3_mlfg.ini");
            if (Directory.Exists(proxy) || (File.Exists(proxy) && (File.GetAttributes(proxy)&FileAttributes.ReparsePoint)!=0))
                throw new InvalidOperationException(invalid);
            return File.Exists(proxy);
        }

        static void SetFsrPreset(Dictionary<string,ComboBox> fields, bool official)
        {
            // Restoring the official loader also blocks auto-discovery of fsr-custom.
            fields["fsr_disable_custom"].Text = official ? "on" : "off";
            foreach (string key in FsrSafetyKeys) fields[key].Text = official ? RuntimeDefault(key) : "off";
        }

        void ApplyFsrLinkSettings()
        {
            hdrOutput.Checked = false;
            foreach (string key in new[] { "frame_generator", "frame_generation", "hdr" })
            {
                SetSettingComboValue(key, key == "hdr" ? "off" : key == "frame_generator" ? "fsr" : "2x");
                SetSettingDirty(key);
            }
        }

        void ExternalFsrOptions()
        {
            using (var dlg = new Form {
                Text=UiLang.T("外置 FSR / 帧生成目录预检与安全联动","External FSR / frame generation checks"),
                StartPosition=FormStartPosition.CenterParent, FormBorderStyle=FormBorderStyle.FixedDialog,
                AutoScaleDimensions=new SizeF(96F,96F), AutoScaleMode=AutoScaleMode.Dpi, MaximizeBox=false, MinimizeBox=false,
                ClientSize=new Size(674,616), BackColor=Theme.BgCanvas, ForeColor=Theme.InkPrimary, Font=Font
            }) {
                var dir = new TextBox { Left=16,Top=16,Width=507,Text=fsrCustomPath.Text,BackColor=Theme.BgField,ForeColor=Theme.InkPrimary };
                dlg.Controls.Add(dir);
                Func<string,int,int,int,Button> button = (title,x,y,w) => {
                    var b = new Button { Left=x,Top=y,Width=w,Height=31,Text=title,FlatStyle=FlatStyle.Flat,BackColor=Theme.BgSurface };
                    dlg.Controls.Add(b);
                    return b;
                };
                var browse=button(UiLang.T("浏览…","Browse…"),534,12,124);
                var status=new Label {Left=16,Top=51,Width=642,Height=46,ForeColor=Theme.Accent,AutoEllipsis=true};
                dlg.Controls.Add(status);
                dlg.Controls.Add(new Label {Left=16,Top=100,Width=642,Height=88,Text=UiLang.T(
                    "只检查组件路径，不验证来源或兼容性。请仅选择可信目录。\n① 代理仅限 SDR，需关 HDR。② 未识别 cinder.exe 时 F8/F9/F10 可能冲突。\n③ 请勿叠加 DittoSR、XeFG 或双重限帧。联动选 FSR 2×，关闭 HDR、自动 VRR、FG 锁帧低延迟与两项 FG 修复。",
                    "Paths only. Use trusted files. Compatibility is unverified.\n1. SDR only. Disable HDR. 2. F8/F9/F10 may conflict if cinder.exe is unrecognized.\n3. Avoid DittoSR, XeFG or double caps. Link sets FSR 2x and disables HDR, auto VRR, FG cap low latency and both FG fixes.")});
                var labels=new[] {
                    UiLang.T("自动 VRR 封顶","Auto VRR cap"), UiLang.T("FG 锁帧低延迟","FG cap low latency"),
                    UiLang.T("外部节拍旁路","External pacer"), UiLang.T("UAV 清零实验","UAV clear"),
                    UiLang.T("后台降噪","Quiet background"),UiLang.T("非零堆实验","Non-zeroed heap"),
                    UiLang.T("光照诊断","Lighting trace"),UiLang.T("抖动诊断","Jitter trace"),
                    UiLang.T("禁用自定义目录","Disable custom FSR"), UiLang.T("FG 车辆修复","FG car fix"),
                    UiLang.T("FG 边缘修复","FG edge fix"),UiLang.T("上传上限 MiB","Upload cap MiB"),
                    UiLang.Tr("AMD 发丝模拟"),UiLang.Tr("AMD RDNA 着色器"),
                    UiLang.Tr("AMD 共享值优化")
                };
                var fields=new Dictionary<string,ComboBox>();
                for (int j=0;j<RuntimeDialogKeys.Length;j++) {
                    string key=RuntimeDialogKeys[j];
                    int x=16+325*(j%2),y=192+34*(j/2);
                    dlg.Controls.Add(new Label {Text=labels[j],Left=x,Top=y+4,Width=179,Height=24});
                    var box=new ComboBox {Left=x+181,Top=y,Width=125,DropDownStyle=ComboBoxStyle.DropDownList};
                    if (key=="texevents_soft_mb") {box.DropDownStyle=ComboBoxStyle.DropDown;box.Items.AddRange(new object[]{"128","256","512"});}
                    else {box.Items.AddRange(new object[]{"off","on"});if (RuntimeDefault(key)=="stock") box.Items.Add("stock");}
                    box.Text=GetVal(runtimeValues,key,RuntimeDefault(key));
                    fields[key]=box;
                    dlg.Controls.Add(box);
                }
                dlg.Controls.Add(new Label {Left=341,Top=427,Width=317,Height=42,ForeColor=Theme.Accent,
                    Text=UiLang.Tr("开启或关闭会重建全部着色器缓存（FULL）。")});
                dlg.Controls.Add(new Label {Left=16,Top=470,Width=642,Height=57,ForeColor=Theme.InkPrimary,
                    Text=UiLang.Tr("宿主 2× 不锁定插件倍率。NoExcuse-FG v1.7.0+ 默认 AUTO（分数自适应）。请在插件 [Home] 菜单固定 2× 或查看 AutoVrrCap 与热键。")});
                var link=button(UiLang.T("一键安全联动","Link safely"),16,531,181);
                var restore=button(UiLang.T("恢复默认官方 FSR","Restore official FSR"),208,531,212);
                var apply=button(UiLang.T("应用","Apply"),434,531,107);
                dlg.CancelButton=button(UiLang.T("取消","Cancel"),550,531,108);
                dlg.CancelButton.DialogResult=DialogResult.Cancel;
                dlg.Controls.Add(new Label {Left=16,Top=575,Width=642,Height=30,Text=UiLang.T("应用后请在主界面保存。","Save on the main page after applying.")});
                bool linked=false,official=false;
                Action inspect=delegate {
                    linked=false; official=false;link.Enabled=false;
                    try {
                        if (dir.Text.Trim().Length==0) {status.Text=UiLang.T("未指定外置目录","No external path selected");return;}
                        link.Enabled=CheckExternalFsr(dir.Text.Trim());
                        status.Text=link.Enabled?UiLang.T("三组件齐全，检测到 rdna3_mlfg.ini","Three components and rdna3_mlfg.ini found"):
                            UiLang.T("三组件齐全，未检测到代理配置","Three components found. No proxy configuration.");
                    } catch(Exception e) {status.Text=e.Message;}
                };
                dir.TextChanged+=delegate {fields["fsr_disable_custom"].Text=dir.Text.Trim().Length==0?"on":"off";inspect();};
                browse.Click+=delegate {using(var picker=new FolderBrowserDialog())if(picker.ShowDialog(dlg)==DialogResult.OK)dir.Text=picker.SelectedPath;};
                restore.Click+=delegate {
                    dir.Text="";official=true;linked=false;
                    SetFsrPreset(fields, true);
                    status.Text=UiLang.T("将仅加载 bin/fsr，关闭代理。","Use bin/fsr only and disable the proxy.");
                };
                link.Click+=delegate {
                    linked=true;official=false;
                    SetFsrPreset(fields, false);
                    status.Text=UiLang.T("已选择安全联动。点击应用以确认。","Safety preset selected. Apply to confirm.");
                };
                apply.Click+=delegate {
                    try {
                        foreach(var pair in fields) ValidateOptionValue(pair.Key,pair.Value.Text.Trim());
                        if (official) fields["fsr_disable_custom"].Text="on";
                        bool disabled=fields["fsr_disable_custom"].Text=="on";
                        if (!disabled && dir.Text.Trim().Length>0 && CheckExternalFsr(dir.Text.Trim()) &&
                            ((!linked && !fsrProxy.Checked) || FsrSafetyKeys.Any(k=>fields[k].Text!="off")))
                            throw new InvalidOperationException(UiLang.T("请先使用安全联动。","Select Link safely first."));
                        if (linked && (disabled || !CheckExternalFsr(dir.Text.Trim()))) throw new InvalidOperationException("Check proxy configuration.");
                        fsrCustomPath.Text=disabled?"":dir.Text.Trim();
                        foreach(var pair in fields) {
                            string value=pair.Value.Text.Trim();
                            if (value!=GetVal(runtimeValues,pair.Key,RuntimeDefault(pair.Key)) || official || linked)
                                dirtyOptionKeys.Add(pair.Key);
                            runtimeValues[pair.Key]=value;
                        }
                        SyncLowRuntime();
                        if(official || disabled || linked) {
                            fsrProxy.Checked=linked;dirtyOptionKeys.Add("fsr_proxy");dirtyOptionKeys.Add("fsr_custom_path");
                        }
                        if(linked) ApplyFsrLinkSettings();
                        MarkUnsaved();dlg.DialogResult=DialogResult.OK;
                    } catch(Exception e) {status.Text=e.Message;}
                };
                inspect();
                FitReview(dlg, Screen.FromControl(this).WorkingArea);
                dlg.ShowDialog(this);
            }
        }

        void LoadPipelineGuard(Dictionary<string, string> opt, bool markDirty)
        {
            pipelineWaitMs = GetVal(opt, "pipeline_wait_ms", markDirty ? pipelineWaitMs : "8");
            keepWorldLoad = GetVal(opt, "keep_world_load", markDirty ? keepWorldLoad : "on").ToLowerInvariant();
            pipelineFreezeGuard.Checked = pipelineWaitMs != "0" || keepWorldLoad == "on";
            if (markDirty && opt.ContainsKey("pipeline_wait_ms")) dirtyOptionKeys.Add("pipeline_wait_ms");
            if (markDirty && opt.ContainsKey("keep_world_load")) dirtyOptionKeys.Add("keep_world_load");
        }

        void DiscardPresetSnapshot()
        {
            lastPresetSnapshot = null;
            if (undoPresetBtn != null) undoPresetBtn.Enabled = false;
        }

        void SavePresetSnapshot()
        {
            var snap = new PresetSnapshot
            {
                Settings = new Dictionary<string, string>(settingsValues, StringComparer.OrdinalIgnoreCase),
                Options = ReadOptionControls(),
                Mode = mode.SelectedIndex,
                DirtySettingKeys = new HashSet<string>(dirtySettingKeys, StringComparer.OrdinalIgnoreCase),
                DirtyOptionKeys = new HashSet<string>(dirtyOptionKeys, StringComparer.OrdinalIgnoreCase),
                WasUnsaved = hasUnsavedChanges
            };
            lastPresetSnapshot = snap;
            if (undoPresetBtn != null) undoPresetBtn.Enabled = true;
        }

        void UndoLastPreset()
        {
            if (lastPresetSnapshot == null) return;
            PresetSnapshot snap = lastPresetSnapshot;
            if (snap.PictureKeys != null)
            {
                // Keep later edits outside this action, including personal controls and startup switches.
                if ((!snap.ChangesMode && mode.SelectedIndex != snap.Mode) || ReadOptionControls().Any(pair =>
                    !snap.OptionKeys.Contains(pair.Key) && snap.Options[pair.Key] != pair.Value))
                    snap.WasUnsaved = true;
                foreach (string key in settingsValues.Keys.Union(snap.Settings.Keys).Except(snap.PictureKeys).ToArray())
                {
                    snap.Settings[key] = GetSettingValue(key);
                    if (dirtySettingKeys.Contains(key))
                    {
                        snap.DirtySettingKeys.Add(key);
                        snap.WasUnsaved = true;
                    }
                }
                foreach (var key in dirtyOptionKeys)
                {
                    if (snap.OptionKeys.Contains(key)) continue;
                    snap.DirtyOptionKeys.Add(key);
                    snap.WasUnsaved = true;
                }
            }
            DiscardPresetSnapshot();
            bool prevLoading = loading;
            loading = true;
            try
            {
                var prevKeys = new List<string>(settingsValues.Keys);
                settingsValues.Clear();
                foreach (string k in prevKeys)
                {
                    if (snap.Settings.ContainsKey(k)) continue;
                    SetSettingComboValue(k, "default");
                    settingsValues.Remove(k);
                    UpdateSettingRowAppearance(k);
                    if (string.Equals(k, "hdr", StringComparison.OrdinalIgnoreCase))
                        hdrOutput.Checked = false;
                    else if (string.Equals(k, "frame_rate", StringComparison.OrdinalIgnoreCase))
                        SetComboByValue(rateRun, "default");
                }
                foreach (var kv in snap.Settings)
                {
                    settingsValues[kv.Key] = kv.Value;
                    SetSettingComboValue(kv.Key, kv.Value);
                    UpdateSettingRowAppearance(kv.Key);
                    if (string.Equals(kv.Key, "hdr", StringComparison.OrdinalIgnoreCase))
                        hdrOutput.Checked = string.Equals(kv.Value, "on", StringComparison.OrdinalIgnoreCase);
                    else if (string.Equals(kv.Key, "frame_rate", StringComparison.OrdinalIgnoreCase))
                        SetComboByValue(rateRun, kv.Value);
                }
                if (snap.ChangesMode) mode.SelectedIndex = snap.Mode;
                if (snap.PictureKeys == null && snap.Options != null) ApplyOptionValues(snap.Options, false);
                else if (snap.OptionKeys.Count > 0)
                    ApplyOptionValues(snap.OptionKeys.ToDictionary(k => k, k => snap.Options[k]), false);
                dirtySettingKeys.Clear();
                if (snap.DirtySettingKeys != null)
                    foreach (string k in snap.DirtySettingKeys) dirtySettingKeys.Add(k);
                dirtyOptionKeys.Clear();
                if (snap.DirtyOptionKeys != null)
                    foreach (string k in snap.DirtyOptionKeys) dirtyOptionKeys.Add(k);
            }
            finally { loading = prevLoading; }
            if (snap.WasUnsaved || controlsDirty) MarkUnsaved();
            else ClearUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1]) ReflowPictureGroups();
            if (tabBuilt[2]) ApplyUntestedFilter();
            ShowStatus(UiLang.T("已撤销上一次画质预设更改。", "Undid last graphics preset change."), Theme.Accent);
        }

        void TrimSettingsToFitVram()
        {
            SavePresetSnapshot();
            bool lowVram = HardwareInfo.IsLowVram(detectedVramGb);
            bool prevLoading = loading;
            loading = true;
            try
            {
                var trims = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
                {
                    { "texture_detail", lowVram ? "1 level down" : "full" },
                    { "reflection_quality", "low" },
                    { "volumetrics_quality", "low" },
                    { "local_shadow_quality", "low" },
                    { "rt_local_shadows", "low" },
                    { "bvh_quality", lowVram ? "low" : "medium" },
                    { "ssro_sample_count", "1" }
                };
                foreach (var kv in trims)
                {
                    SetSettingComboValue(kv.Key, kv.Value);
                    SetSettingDirty(kv.Key);
                    UpdateSettingRowAppearance(kv.Key);
                }
            }
            finally { loading = prevLoading; }
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            ShowStatus(UiLang.T("已按显存容量执行显存适配降档（可点击「撤销预设」恢复）。", "Trimmed heavy VRAM settings to fit GPU (click Undo Preset to revert)."), Theme.Accent);
        }

        void ExportSettingsToml()
        {
            using (var dlg = new SaveFileDialog())
            {
                dlg.Filter = "TOML Preset (*.toml)|*.toml";
                dlg.FileName = "cinder-preset.toml";
                if (dlg.ShowDialog(this) != DialogResult.OK) return;
                var sb = new StringBuilder();
                sb.AppendLine("# Cinder Launcher Preset Export");
                sb.AppendLine("[settings]");
                foreach (SettingDef def in PersistedSettings)
                {
                    string val = GetSettingValue(def.Key);
                    if (!string.Equals(val, "default", StringComparison.OrdinalIgnoreCase))
                        sb.AppendLine(def.Key + " = \"" + EscapeTomlString(val) + "\"");
                }
                sb.AppendLine();
                sb.AppendLine("[options]");
                foreach (var kv in ReadOptionControls())
                {
                    sb.AppendLine(kv.Key + " = \"" + EscapeTomlString(kv.Value ?? "") + "\"");
                }
                File.WriteAllText(dlg.FileName, sb.ToString(), new UTF8Encoding(false));
                ShowStatus(UiLang.T("已导出配置到：", "Exported preset to: ") + dlg.FileName, Theme.Accent);
            }
        }

        void ImportSettingsToml()
        {
            using (var dlg = new OpenFileDialog())
            {
                dlg.Filter = "TOML Preset (*.toml)|*.toml";
                if (dlg.ShowDialog(this) != DialogResult.OK) return;
                ImportSettingsLines(File.ReadAllLines(dlg.FileName, Encoding.UTF8));
            }
        }

        void ImportSettingsLines(string[] lines)
        {
            var knownOptions = ReadOptionControls();
            var pendingSettings = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            var pendingOptions = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            string section = "";
            for (int i = 0; i < lines.Length; i++)
            {
                string line = lines[i].Trim();
                if (line.Length == 0 || line.StartsWith("#")) continue;
                if (line.StartsWith("["))
                {
                    if (!line.EndsWith("]"))
                    {
                        ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行）：无效分区头。", "TOML import aborted (line {0}): invalid section header.", i + 1), Theme.WarnText);
                        return;
                    }
                    section = line.Substring(1, line.Length - 2).Trim().ToLowerInvariant();
                    continue;
                }
                int eq = line.IndexOf('=');
                if (eq <= 0)
                {
                    ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行）：缺少 '='。", "TOML import aborted (line {0}): missing '='.", i + 1), Theme.WarnText);
                    return;
                }
                string key = line.Substring(0, eq).Trim().ToLowerInvariant();
                string rawVal = line.Substring(eq + 1);
                string val;
                string parseErr;
                if (!TryParseTomlValue(rawVal, out val, out parseErr))
                {
                    ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行，{1}）：{2}。", "TOML import aborted (line {0}, {1}): {2}.", i + 1, key, parseErr), Theme.WarnText);
                    return;
                }
                if (section == "settings")
                {
                    string canonKey = F10SettingsCatalog.NormalizeSettingKey(key);
                    SettingDef def;
                    if (!AllSettingDefs.TryGetValue(canonKey, out def))
                    {
                        ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行）：未知设置项 {1}。", "TOML import aborted (line {0}): unknown setting key {1}.", i + 1, key), Theme.WarnText);
                        return;
                    }
                    string trimmedVal = val.Trim();
                    if (!IsValidSettingValue(def, trimmedVal))
                    {
                        ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行）：{1} = {2} 无效。", "TOML import aborted (line {0}): invalid value {1} = {2}.", i + 1, canonKey, val), Theme.WarnText);
                        return;
                    }
                    if (pendingSettings.ContainsKey(canonKey))
                    {
                        ShowStatus(UiLang.Format("TOML 第 {0} 行键重复：{1}", "Duplicate TOML key on line {0}: {1}", i + 1, key), Theme.WarnText);
                        return;
                    }
                    pendingSettings[canonKey] = trimmedVal;
                }
                else if (section == "options")
                {
                    if (!knownOptions.ContainsKey(key))
                    {
                        ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行）：未知选项键 {1}。", "TOML import aborted (line {0}): unknown option key {1}.", i + 1, key), Theme.WarnText);
                        return;
                    }
                    bool isPath = string.Equals(key, "fsr_custom_path", StringComparison.OrdinalIgnoreCase);
                    string checkVal = isPath ? val.Trim() : val.Trim().ToLowerInvariant();
                    if (!IsValidOptionValue(key, checkVal))
                    {
                        ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行）：{1} = {2} 无效。", "TOML import aborted (line {0}): invalid value {1} = {2}.", i + 1, key, val), Theme.WarnText);
                        return;
                    }
                    if (pendingOptions.ContainsKey(key))
                    {
                        ShowStatus(UiLang.Format("TOML 第 {0} 行键重复：{1}", "Duplicate TOML key on line {0}: {1}", i + 1, key), Theme.WarnText);
                        return;
                    }
                    pendingOptions[key] = checkVal;
                }
                else
                {
                    ShowStatus(UiLang.Format("TOML 导入失败（第 {0} 行）：不支持的分区 [{1}]。", "TOML import aborted (line {0}): unsupported section [{1}].", i + 1, section), Theme.WarnText);
                    return;
                }
            }

            int applied = pendingSettings.Count + pendingOptions.Count;
            if (applied == 0)
            {
                ShowStatus(UiLang.T("TOML 文件不包含可导入的设置项。", "TOML file contains no importable settings."), Theme.WarnText);
                return;
            }

            SavePresetSnapshot();
            bool prevLoading = loading;
            loading = true;
            try
            {
                foreach (var kv in pendingSettings)
                {
                    settingsValues[kv.Key] = kv.Value;
                    SetSettingComboValue(kv.Key, kv.Value);
                    SetSettingDirty(kv.Key);
                    UpdateSettingRowAppearance(kv.Key);
                    if (string.Equals(kv.Key, "hdr", StringComparison.OrdinalIgnoreCase))
                        hdrOutput.Checked = string.Equals(kv.Value, "on", StringComparison.OrdinalIgnoreCase);
                    else if (string.Equals(kv.Key, "frame_rate", StringComparison.OrdinalIgnoreCase))
                        SetComboByValue(rateRun, kv.Value);
                }
                if (pendingOptions.Count > 0) ApplyOptionValues(pendingOptions, true);
                if (pendingOptions.ContainsKey("xefg_mult")) SyncXeRate(true);
                else if (pendingSettings.ContainsKey("frame_generation") || pendingSettings.ContainsKey("frame_generator"))
                    SyncXeRate(false);
            }
            finally { loading = prevLoading; }
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1]) ReflowPictureGroups();
            if (tabBuilt[2]) ApplyUntestedFilter();
            ShowStatus(UiLang.Format("已从 TOML 导入 {0} 项设置。", "Imported {0} settings from TOML.", applied), Theme.Accent);
        }

        void RunEnableLargePages()
        {
            string script = Path.Combine(CinderRoot, "tools", "enable-large-pages.ps1");
            if (!File.Exists(script))
            {
                ShowStatus(UiLang.T("找不到大页授权脚本：", "Large-pages helper script not found: ") + script, Theme.WarnText);
                return;
            }
            Process.Start(new ProcessStartInfo
            {
                FileName = "powershell.exe",
                Arguments = "-NoProfile -ExecutionPolicy Bypass -File \"" + script + "\"",
                UseShellExecute = true
            });
            ShowStatus(UiLang.T("已启动 2 MB 大页权限授权脚本（需 UAC 管理员确认，生效后重启或重新登录）。", "Started 2 MB large-pages helper (requires UAC; sign out or reboot after granting)."), Theme.Accent);
        }

        bool toolRunning;
        bool backupRunning;
        bool offerRecovery;

        async void BackupLocalSaves()
        {
            if (toolRunning || runningProcess != null || IsProcessRunning("cinder"))
            {
                ShowStatus(UiLang.T("请等游戏和工具退出后再备份。", "Close the game and tools before backing up."), Theme.WarnText);
                return;
            }
            toolRunning = backupRunning = true;
            try
            {
                string parent = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                if (string.IsNullOrWhiteSpace(parent)) throw new IOException(UiLang.T("无法定位本地应用数据目录。", "Local application data folder unavailable."));
                string dest = Path.Combine(parent, "Cinder", "SaveBackups");
                int code = -1;
                ShowStatus(UiLang.T("正在校验并备份本地存档…", "Verifying and backing up local saves…"), Theme.InkSecondary);
                string output = await Task.Run(() => RunCinderSubcommand("saves --verify --backup \"" + dest + "\"", out code));
                if (IsDisposed || Disposing) return;
                if (code != 0)
                {
                    ShowStatus(UiLang.T("存档备份未完成。", "Save backup incomplete."), Theme.WarnText);
                    MessageBox.Show(this, output.Length > 1400 ? output.Substring(output.Length - 1400) : output,
                        UiLang.Tr("备份本地存档"), MessageBoxButtons.OK, MessageBoxIcon.Warning);
                    return;
                }
                ShowStatus(UiLang.T("已备份本启动器 data 目录下的存档。", "Backed up saves from this launcher's data folder."), Theme.Accent);
                OpenFolder(dest);
            }
            catch (Exception error) { if (!IsDisposed && !Disposing) ShowStatus(error.Message, Theme.WarnText); }
            finally { toolRunning = backupRunning = false; }
        }

        async void RunCinderToolDialog(string args, string titleZh)
        {
            if (toolRunning) return;
            toolRunning = true;
            try
            {
                int code = -1;
                ShowStatus(UiLang.Tr(titleZh) + "…", Theme.InkSecondary);
                string output = await Task.Run(() => RunCinderSubcommand(args, out code));
                if (IsDisposed || Disposing) return;
                string title = UiLang.Tr(titleZh) + " (exit " + code + ")";
                ShowStatus(title, code == 0 ? Theme.Accent : Theme.WarnText);
                MessageBox.Show(this, string.IsNullOrWhiteSpace(output) ? UiLang.T("（无输出）", "(No output)") : output,
                    title, MessageBoxButtons.OK, code == 0 ? MessageBoxIcon.Information : MessageBoxIcon.Warning);
            }
            catch (Exception error)
            {
                if (!IsDisposed && !Disposing) ShowStatus(error.Message, Theme.WarnText);
            }
            finally { toolRunning = false; }
        }

        int AddKeycapHint(Control parent, string keyText, string descText, int x, int y)
        {
            var badge = new PillBadge
            {
                Text = keyText,
                Font = fontMicro,
                PillBackColor = Theme.BgField,
                PillForeColor = Theme.Accent,
                PillBorderColor = Theme.BorderControl
            };
            int bw = keyText.Length > 4 ? 84 : 48;
            badge.SetBounds(x, y, bw, 22);
            parent.Controls.Add(badge);

            int dx = x + bw + 8;
            int dw = 74;
            Label desc = LabelAt(parent, descText, dx, y, dw, 22, Theme.InkSecondary);
            desc.Font = fontSmall;
            return dx + dw;
        }

        void BuildPicturePage(Panel page)
        {
            pictureScrollPanel = new DarkScrollPanel(936)
            {
                BackColor = Theme.BgCanvas,
                Bounds = new Rectangle(0, 48, 936, 552),
                TabStop = false
            };
            page.Controls.Add(pictureScrollPanel);
            pictureEmpty = LabelAt(pictureScrollPanel.ContentHost, "这个分类没有已修改的设置。关闭「仅看已修改项」可查看全部。", 24, 72, 868, 38, Theme.InkSecondary);
            pictureEmpty.TextAlign = ContentAlignment.MiddleCenter;
            pictureEmpty.Visible = false;

            // Card 1: 一体画面预设（画面 + 进阶画质）
            string[] resIds = F10SettingsCatalog.RenderPresetIds;
            const int stripY = 174;
            CardPanel studioCard = Card(pictureScrollPanel.ContentHost, 24, 4, 868, stripY + 48);
            pictureStudioCard = studioCard;
            studioCard.FillColor = Color.FromArgb(20, 32, 44);
            studioCard.BackColor = studioCard.FillColor;
            studioCard.GradientBottomColor = Theme.BgSurface;
            studioCard.BorderColor = Theme.AccentBorder;
            Label studioHead = LabelAt(studioCard, "画质方案", 20, 11, 94, 26, Theme.InkPrimary);
            studioHead.Font = fontHeading;
            LabelAt(studioCard, "选择方案预览差异，保留输出、超分和帧生成。", 114, 12, 610, 24, Theme.InkSecondary).Font = fontSmall;
            DarkButton picRecommendBtn = ButtonAt(studioCard, "硬件建议", 734, 12, 114, 26, ButtonTone.Secondary, ButtonGlyph.None, ShowHardwareRecommendDialog, false);
            picRecommendBtn.Font = fontSmall;
            BindTip(picRecommendBtn, "查看硬件建议和社区设置。保存或启动后写入。");

            for (int i = 0; i < resIds.Length; i++)
            {
                string rId = resIds[i];
                const int gap = 7;
                int stride = (828 + gap) / resIds.Length;
                var card = new PresetCard
                {
                    ResId = rId,
                    AccessibleName = F10SettingsCatalog.BuildRenderPreset(rId).Title,
                    Font = Font,
                    Bounds = new Rectangle(20 + i * stride, 44, stride - gap, 94)
                };
                card.Click += delegate { RunAction(() => ApplyRenderPreset(rId, true)); };
                studioCard.Controls.Add(card);
                presetCards.Add(card);
                ConfigurePresetCard(card);
            }

            PlaceLabel(studioCard, presetContext, "", 20, 141, 828, 26, Theme.InkSecondary);
            presetContext.Font = fontSmall;
            presetContext.AutoEllipsis = true;

            // Live render pipeline strip
            var stripPanel = new DoubleBufferedPanel
            {
                BackColor = Theme.BgField,
                Bounds = new Rectangle(20, stripY, 828, 36),
                TabStop = false
            };
            stripPanel.Paint += delegate(object sender, PaintEventArgs e)
            {
                using (var pen = new Pen(Theme.BorderSubtle, 1f))
                    e.Graphics.DrawRectangle(pen, 0, 0, stripPanel.Width - 1, stripPanel.Height - 1);
            };
            studioCard.Controls.Add(stripPanel);

            PlaceLabel(stripPanel, pipelinePreviewMain, UiLang.Tr("实时渲染计算中…"), 12, 6, 650, 24, Theme.InkPrimary);
            pipelinePreviewMain.Font = fontSmall;
            pipelinePreviewMain.AutoEllipsis = true;
            ConfigureBadge(stripPanel, pipelineLoadBadge, 672, 6, 144, 24, Theme.AccentSoft, Theme.Accent, Theme.AccentBorder);

            // Section filter chips bar
            var filterBar = new DoubleBufferedPanel
            {
                BackColor = Theme.BgCanvas,
                Bounds = new Rectangle(24, 7, 868, 34),
                TabStop = false
            };
            page.Controls.Add(filterBar);

            string[] secNames = { "全部", "核心与超分", "低延迟与显示", "视野与视角", "环境与交通", "后期与纯净度", "实验与内存" };
            int[] secWidths = { 46, 82, 98, 86, 80, 92, 84 };
            int sx = 0;
            for (int i = 0; i < secNames.Length; i++)
            {
                string sec = secNames[i];
                int cw = secWidths[i];
                var chip = new FilterChip
                {
                    Text = UiLang.Tr(sec),
                    ValueTag = sec,
                    Font = fontSmall,
                    Selected = sec == selectedPictureSection,
                    Bounds = new Rectangle(sx, 3, cw, 28)
                };
                BindText(chip, sec);
                chip.Click += delegate
                {
                    selectedPictureSection = sec;
                    for (int j = 0; j < pictureSectionChips.Count; j++)
                        pictureSectionChips[j].Selected = pictureSectionChips[j].ValueTag == sec;
                    ReflowPictureGroups(true);
                };
                filterBar.Controls.Add(chip);
                pictureSectionChips.Add(chip);
                sx += cw + 4;
            }

            CheckAt(filterBar, pictureExpert, "专家模式", 604, 2, 112);
            pictureExpert.Font = fontSmall;
            pictureExpert.CheckedChanged += delegate
            {
                if (!pictureExpert.Checked && selectedPictureSection == "实验与内存")
                {
                    selectedPictureSection = "全部";
                    foreach (var chip in pictureSectionChips) chip.Selected = chip.ValueTag == selectedPictureSection;
                }
                ReflowPictureGroups(true);
            };
            CheckAt(filterBar, pictureModifiedOnly, "仅看已修改项", 720, 2, 148);
            pictureModifiedOnly.Font = fontSmall;
            pictureModifiedOnly.CheckedChanged += delegate { ReflowPictureGroups(true); };

            var byKey = new Dictionary<string, SettingDef>(StringComparer.OrdinalIgnoreCase);
            foreach (SettingDef def in F10SettingsCatalog.PictureSettings)
                byKey[def.Key] = def;

            var placed = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var groups = new List<KeyValuePair<string, string[]>>
            {
                new KeyValuePair<string, string[]>("核心与超分", CorePictureKeys),
                new KeyValuePair<string, string[]>("低延迟与显示", new[]
                {
                    "antilag2", "reflex", "sync_interval", "hud_placement", "hud_scale",
                    "hdr", "hdr_paper_white", "hdr_peak_nits"
                }),
                new KeyValuePair<string, string[]>("视野与视角", new[]
                {
                    "first_person", "fov_third_on_foot", "fov_third_vehicle",
                    "fov_first_on_foot", "fov_first_vehicle"
                }),
                new KeyValuePair<string, string[]>("环境与交通", WorldPictureKeys),
                new KeyValuePair<string, string[]>("后期与纯净度", new[]
                {
                    "texture_detail", "exposure", "gamma", "vignette", "film_grain", "lens_flares",
                    "motion_blur", "motion_blur_limit", "motion_blur_scale", "scaling_mode", "taa"
                }),
                new KeyValuePair<string, string[]>("实验与内存", new[]
                {
                    "weather_fix", "nvapi_cvv", "keep_graphics_pipelines"
                })
            };

            var remaining = new List<string>();
            foreach (var g in groups)
                foreach (string k in g.Value) placed.Add(k);
            foreach (SettingDef def in F10SettingsCatalog.PictureSettings)
                if (!placed.Contains(def.Key)) remaining.Add(def.Key);
            if (remaining.Count > 0)
                groups.Add(new KeyValuePair<string, string[]>("其他设置", remaining.ToArray()));

            foreach (var group in groups)
            {
                var defs = new List<SettingDef>();
                foreach (string k in group.Value)
                {
                    SettingDef def;
                    if (byKey.TryGetValue(k, out def)) defs.Add(def);
                }
                if (defs.Count == 0) continue;

                CardPanel card = Card(pictureScrollPanel.ContentHost, 24, pictureStudioCard.Bottom + 12, 868, 120);
                Heading(card, group.Key);
                Label countLbl = new Label();
                PlaceLabel(card, countLbl, UiLang.Format("{0} 项", "{0} items", defs.Count), 760, 13, 88, 24, Theme.InkMuted);
                countLbl.Font = fontSmall;
                countLbl.TextAlign = ContentAlignment.MiddleRight;

                var block = new PictureGroupBlock
                {
                    GroupKey = group.Key,
                    Title = group.Key,
                    Card = card,
                    CountLabel = countLbl
                };

                for (int i = 0; i < defs.Count; i++)
                {
                    PictureCellItem cell = CreatePictureGridCell(card, defs[i], 404);
                    block.Cells.Add(cell);
                }

                pictureGroups.Add(block);
            }


        }

        PictureCellItem CreatePictureGridCell(Control parent, SettingDef def, int width)
        {
            var box = new DoubleBufferedPanel
            {
                BackColor = Theme.BgSurface,
                Size = new Size(width, 80),
                TabStop = false
            };
            parent.Controls.Add(box);

            int badgeW = 68;
            int resetW = 24;
            Label nameLabel = new Label();
            PlaceLabel(box, nameLabel, def.Label, 0, 0, width - badgeW - resetW - 10, 22, Theme.InkPrimary);
            nameLabel.AutoEllipsis = true;


            var resetBtn = new DarkButton
            {
                Text = "",
                Tone = ButtonTone.Ghost,
                Glyph = ButtonGlyph.Reset,
                CornerRadius = 5,
                Visible = false,
                Bounds = new Rectangle(width - badgeW - resetW - 6, 0, resetW, 22)
            };
            string capturedKey = def.Key;
            resetBtn.Click += delegate
            {
                SetSettingComboValue(capturedKey, "default");
                SetSettingDirty(capturedKey);
                UpdateSettingRowAppearance(capturedKey);
                if (capturedKey == "hdr" && !syncingHdr)
                {
                    syncingHdr = true;
                    try { hdrOutput.Checked = false; }
                    finally { syncingHdr = false; }
                }
                MarkUnsaved();
                UpdateModifiedCounters();
                UpdateSummaryBadges();
                UpdateLivePipelinePreview();
                if (pictureModifiedOnly.Checked) ReflowPictureGroups();
            };
            box.Controls.Add(resetBtn);

            var whenBadge = new PillBadge();
            ApplyWhenBadgeStyle(whenBadge, def.WhenNote);
            whenBadge.Font = fontMicro;
            whenBadge.SetBounds(width - badgeW, 1, badgeW, 20);
            box.Controls.Add(whenBadge);

            Label descLabel = new Label();
            PlaceLabel(box, descLabel, def.Description, 0, 22, width, 18, Theme.InkMuted);
            descLabel.Font = fontSmall;
            descLabel.AutoEllipsis = true;

            SettingDef capDef = def;
            RegisterLang(delegate
            {
                nameLabel.Text = capDef.Label;
                descLabel.Text = capDef.Description;
                ApplyWhenBadgeStyle(whenBadge, capDef.WhenNote);
                whenBadge.Invalidate();
                hints.SetToolTip(resetBtn, UiLang.Format("恢复「{0}」为默认值", "Reset '{0}' to default", capDef.Label));
                string detail = capDef.Description + "  [" + capDef.Key + "]";
                if (capDef.Key == "keep_graphics_pipelines")
                    detail += Environment.NewLine + UiLang.Tr("运行层曾记录约 65 GiB 进程提交量。关闭后仍可保留历史热管线。");
                hints.SetToolTip(nameLabel, detail);
                hints.SetToolTip(descLabel, detail);
            });

            var combo = new DarkComboBox();
            if (def.Key == "resolution")
            {
                ComboAt(box, combo, 0, 44, width - 104, def.LabelZh, def.Choices.Cast<object>().ToArray());
                resolutionAspectFilter = new DarkComboBox();
                ComboAt(box, resolutionAspectFilter, width - 96, 44, 96, "比例筛选", UiLang.Choices(ResolutionAspects));
                resolutionAspectFilter.SelectedIndex = 0;
                BindTip(resolutionAspectFilter, "按宽高比筛选分辨率，保留当前选择和自动项。");
                resolutionAspectFilter.SelectedIndexChanged += delegate { ApplyResolutionAspectFilter(); };
            }
            else
            {
                var choices = def.Choices.Where(c => c.Value != "dlss" || !HardwareInfo.IsAmd(detectedGpuName));
                // The catalog shares choice arrays. Bind the label to this row and
                // window without changing the shared choices or the saved token.
                ComboAt(box, combo, 0, 44, width, def.LabelZh, choices.Select(c =>
                    c.Value == "default" ? new SettingChoice("default", () => DefaultLabel(def)) : c).Cast<object>().ToArray());
            }

            box.Enter += delegate { pictureScrollPanel.BringRowIntoView(box); };
            settingDefs[def.Key] = def;
            settingLabels[def.Key] = nameLabel;
            settingCombos[def.Key] = combo;
            if (def.Key == "heat_haze")
            {
                Action refresh = delegate
                {
                    combo.Enabled = heatHaze.Checked;
                    descLabel.Text = heatHaze.Checked ? capDef.Description :
                        UiLang.T("启动选项已禁用热浪。勾选「允许 F10 调节热浪」后可用。", "Enable F10 Heat Haze in launch options to edit this.");
                };
                heatHaze.CheckedChanged += delegate { refresh(); };
                RegisterLang(refresh);
                refresh();
            }
            settingResetBtns[def.Key] = resetBtn;

            combo.SelectedIndexChanged += delegate
            {
                if (loading || filteringResolution) return;
                SettingChoice ch = combo.SelectedItem as SettingChoice;
                settingsValues[capturedKey] = ch != null ? ch.Value : "default";
                if (capturedKey == "frame_generation" || capturedKey == "frame_generator") SyncXeRate(false);
                if (capturedKey == "resolution")
                {
                    ApplyResolutionAspectFilter();
                    UpdateSummaryBadges();
                }
                SetSettingDirty(capturedKey);
                UpdateSettingRowAppearance(capturedKey);
                MarkUnsaved();
                UpdateModifiedCounters();
                UpdateLivePipelinePreview();
                if (capturedKey == "hdr" && !syncingHdr)
                {
                    syncingHdr = true;
                    try { hdrOutput.Checked = string.Equals(settingsValues["hdr"], "on", StringComparison.OrdinalIgnoreCase); }
                    finally { syncingHdr = false; }
                }
                else if (capturedKey == "weather_fix" && string.Equals(settingsValues["weather_fix"], "on", StringComparison.OrdinalIgnoreCase))
                {
                    ShowStatus(UiLang.Tr("注意：天气与季节修复会写入存档且不可逆，开启前建议先备份 Cinder\\data 存档（下次启动生效）。"), Theme.WarnText);
                }
                else if (capturedKey == "upscaler" || capturedKey == "frame_generation" || capturedKey == "frame_generator" || capturedKey == "antilag2")
                {
                    CheckFrameGenAdvisory();
                }
                if (pictureModifiedOnly.Checked) ReflowPictureGroups();
            };

            return new PictureCellItem { Def = def, Container = box };
        }

        static readonly string[] CorePictureKeys =
        {
            "resolution", "upscaler", "upscaler_mode", "upscaler_sharpening", "frame_generation", "frame_generator", "language"
        };

        static readonly string[] WorldPictureKeys = { "ped_density", "traffic_density", "parked_density", "heat_haze" };
        static readonly HashSet<string> CommonPictureKeys = new HashSet<string>(CorePictureKeys.Concat(WorldPictureKeys), StringComparer.OrdinalIgnoreCase)
        {
            "hdr", "sync_interval", "antilag2", "reflex", "first_person", "fov_third_on_foot",
            "fov_third_vehicle", "texture_detail", "motion_blur", "gamma", "film_grain"
        };

        void ReflowPictureGroups(bool resetScroll = false)
        {
            if (pictureScrollPanel == null) return;
            bool modOnly = pictureModifiedOnly != null && pictureModifiedOnly.Checked;
            foreach (var chip in pictureSectionChips)
                chip.Visible = pictureExpert.Checked || chip.ValueTag != "实验与内存";
            NativeMethods.SetRedraw(pictureScrollPanel, false);
            pictureScrollPanel.SuspendLayout();
            pictureScrollPanel.ContentHost.SuspendLayout();
            try
            {
                pictureScrollPanel.BeginRows();
                if (resetScroll) pictureScrollPanel.ScrollToTop();
                float scale = uiScale;
                int cardX = pictureStudioCard != null ? pictureStudioCard.Left : (int)Math.Round(24 * scale);
                int cardW = pictureStudioCard != null ? pictureStudioCard.Width : (int)Math.Round(868 * scale);
                int padX = (int)Math.Round(20 * scale);
                int colGap = (int)Math.Round(20 * scale);
                int columns = cardW >= Px(1270) ? 3 : cardW >= Px(810) ? 2 : 1;
                int colW = Math.Max(100, (cardW - padX * 2 - colGap * (columns - 1)) / columns);
                int headerH = (int)Math.Round(48 * scale);
                int rowGap = Math.Max(4, (int)Math.Round(6 * scale));
                int cardGap = Math.Max(8, (int)Math.Round(14 * scale));
                int bottomPad = Math.Max(6, (int)Math.Round(10 * scale));
                bool showStudio = selectedPictureSection == "全部" && !modOnly;
                pictureStudioCard.Visible = showStudio;
                int cardY = showStudio ? pictureStudioCard.Bottom + cardGap : bottomPad;

                foreach (PictureGroupBlock block in pictureGroups)
                {
                    bool catMatch = selectedPictureSection == "全部" || string.Equals(selectedPictureSection, block.GroupKey, StringComparison.OrdinalIgnoreCase);
                    var visibleCells = new List<PictureCellItem>();
                    if (catMatch)
                    {
                        for (int i = 0; i < block.Cells.Count; i++)
                        {
                            PictureCellItem cell = block.Cells[i];
                            string key = cell.Def.Key;
                            bool show = modOnly ? IsSettingModified(key) : pictureExpert.Checked || CommonPictureKeys.Contains(key);
                            if (HardwareInfo.IsAmd(detectedGpuName) && (key == "reflex" || key == "nvapi_cvv") && !IsSettingModified(key)) show = false;
                            cell.Container.Visible = show;
                            if (show) visibleCells.Add(cell);
                        }
                    }
                    else
                    {
                        for (int i = 0; i < block.Cells.Count; i++) block.Cells[i].Container.Visible = false;
                    }

                    if (visibleCells.Count == 0)
                    {
                        block.Card.Visible = false;
                        continue;
                    }

                    int cellH = visibleCells[0].Container.Height;
                    int pitchY = cellH + rowGap;

                    for (int i = 0; i < visibleCells.Count; i++)
                    {
                        int col = i % columns;
                        int row = i / columns;
                        int cx = padX + col * (colW + colGap);
                        int cy = headerH + row * pitchY;
                        Panel cell = visibleCells[i].Container;
                        cell.SetBounds(cx, cy, colW, cellH);
                        FitRow(cell, 404);
                    }

                    int rows = (visibleCells.Count + columns - 1) / columns;
                    int cardH = headerH + rows * pitchY + bottomPad;
                    block.Card.SetBounds(cardX, cardY, cardW, cardH);
                    pictureScrollPanel.IncludeRow(block.Card);
                    block.CountLabel.Left = cardW - padX - block.CountLabel.Width;
                    block.CountLabel.Text = modOnly
                        ? UiLang.Format("{0} / {1} 项", "{0} / {1}", visibleCells.Count, block.Cells.Count)
                        : UiLang.Format("{0} 项", "{0} items", block.Cells.Count);
                    cardY += cardH + cardGap;
                }
                pictureEmpty.Visible = cardY == bottomPad;
                pictureScrollPanel.ContentHeight = cardY + bottomPad;
            }
            finally
            {
                pictureScrollPanel.ContentHost.ResumeLayout(true);
                pictureScrollPanel.ResumeLayout(true);
                NativeMethods.SetRedraw(pictureScrollPanel, true);
                pictureScrollPanel.Invalidate(true);
            }
        }

        bool IsCleanShadowsEffective()
        {
            string val = GetComboValue(cleanShadows, "auto").Trim().ToLowerInvariant();
            if (val == "on") return true;
            if (val == "off") return false;
            return HardwareInfo.IsRdna4(detectedGpuName);
        }

        static string EffectivePresetValue(string resId, bool clean, string key, string value)
        {
            return resId == F10SettingsCatalog.ProId && clean && key == "rt_local_shadows" ? "low" : value;
        }

        bool IsRenderPresetMatched(string resId)
        {
            GraphicsPreset preset = F10SettingsCatalog.BuildRenderPreset(resId);
            if (!string.Equals(GetComboValue(consolePreset, "default"), preset.ConsoleBase, StringComparison.OrdinalIgnoreCase))
                return false;
            bool clean = IsCleanShadowsEffective();
            return preset.Matches(GetSettingValue, (key, value) => EffectivePresetValue(preset.ResId, clean, key, value));
        }

        static bool HasXeRuntime()
        {
            return File.Exists(Path.Combine(CinderRoot, "bin", "libxess_fg.dll"))
                && File.Exists(Path.Combine(CinderRoot, "bin", "libxell.dll"));
        }

        // launch.ps1 clears inherited CINDER_* and reads user.env relative to CinderRoot.
        static string RuntimeFolder(string key)
        {
            string value = null;
            string path = Path.Combine(CinderRoot, "user.env");
            if (!File.Exists(path)) return null;
            try
            {
                foreach (string line in File.ReadLines(path))
                {
                    int sep = line.IndexOf('=');
                    if (sep < 1 || !string.Equals(line.Substring(0, sep).Trim(), key, StringComparison.OrdinalIgnoreCase)) continue;
                    value = line.Substring(sep + 1).Trim();
                    if (value.Length >= 2 && (value[0] == '"' || value[0] == '\'') && value[value.Length - 1] == value[0])
                        value = value.Substring(1, value.Length - 2);
                }
                return string.IsNullOrWhiteSpace(value) ? null : Path.Combine(CinderRoot, value);
            }
            catch (ArgumentException) { return ""; }
            catch (IOException) { return ""; }
            catch (UnauthorizedAccessException) { return ""; }
        }

        static bool HasXeSrRuntime()
        {
            string custom = RuntimeFolder("CINDER_XESS_PATH");
            if (custom != null) return HasPayload(custom, "libxess.dll");
            return HasPayload(Path.Combine(CinderRoot, "bin", "xess"), "libxess.dll")
                || HasPayload(Path.Combine(CinderRoot, "bin"), "libxess.dll");
        }

        static bool HasPayload(string folder, string name)
        {
            try
            {
                if (string.IsNullOrEmpty(folder)) return false;
                var file = new FileInfo(Path.Combine(folder, name));
                return file.Exists && file.Length > 0;
            }
            catch (ArgumentException) { return false; }
            catch (IOException) { return false; }
            catch (UnauthorizedAccessException) { return false; }
            catch (NotSupportedException) { return false; }
        }

        string NeuralRenderingProblem()
        {
            string folder = RuntimeFolder("CINDER_NR_PATH");
            if (folder == null) folder = Path.Combine(CinderRoot, "bin", "nr");
            var missing = new List<string>();
            if (!HasPayload(folder, "vodka_nr.dll")) missing.Add("vodka_nr.dll");
            if (!HasPayload(folder, @"dlssnr-amd\CC_SMALL_FP8.bin") && !HasPayload(folder, @"dlssnr-amd\CC_SILVER_AARDWOLD.bin"))
                missing.Add(UiLang.T("dlssnr-amd 中的 CC_SMALL_FP8.bin 或 CC_SILVER_AARDWOLD.bin", "CC_SMALL_FP8.bin or CC_SILVER_AARDWOLD.bin in dlssnr-amd"));
            if (missing.Count > 0) return UiLang.Format("AMD 神经渲染缺少 {0}（目录 {1}）", "AMD Neural Rendering requires {0} in {1}", string.Join(", ", missing), folder);
            if (!HardwareInfo.IsRdna3(detectedGpuName) && !HardwareInfo.IsRdna4(detectedGpuName))
                return UiLang.T("神经渲染需要 AMD RX 7000 或 RX 9000。", "Neural rendering requires AMD RX 7000 or RX 9000.");
            return null;
        }

        void CheckFrameGenAdvisory()
        {
            string up = GetSettingValue("upscaler").ToLowerInvariant();
            string fg = GetSettingValue("frame_generation").ToLowerInvariant();
            string fgGen = GetSettingValue("frame_generator").ToLowerInvariant();
            string al2 = GetSettingValue("antilag2").ToLowerInvariant();

            bool fgOn = fg == "2x" || fg == "3x" || fg == "4x" || fg == "5x" || fg == "6x";
            bool fgMulti = fg == "3x" || fg == "4x" || fg == "5x" || fg == "6x";

            if (up == "dlss" && HardwareInfo.IsAmd(detectedGpuName))
                ShowStatus(UiLang.T("Radeon 请选自动、FSR 或 XeSS。", "Use Auto, FSR or XeSS on Radeon."), Theme.WarnText);
            else if (up == "xess" && !HasXeSrRuntime())
                ShowStatus(UiLang.Tr("缺少 Cinder\\bin\\libxess.dll（或 bin\\xess\\libxess.dll），Intel XeSS 超分本机不可用，建议改选 AMD FSR。"), Theme.WarnText);
            else if (fgOn && isRadeon && fgGen == "dlss")
                ShowStatus(UiLang.Tr("Radeon 不支持 DLSS 帧生成。要关闭插帧，请把「帧生成」设为关。"), Theme.WarnText);
            else if (fgOn && up == "off")
                ShowStatus(UiLang.Tr("注意：帧生成需要开启超分辨率（FSR / DLSS / XeSS / DittoSR），当前关闭超分时帧生成不会生效。"), Theme.WarnText);
            else if (fgMulti && (fgGen == "fsr" || fgGen == "ditto"))
                ShowStatus(UiLang.Tr("注意：此版本的 FSR / DittoSR 最多支持 2x；如需 3x~6x 请改用 MVFG 或支持多帧的 DLSS。"), Theme.WarnText);
            else if (fgOn && fgGen == "xess")
                ShowStatus(UiLang.Tr(HasXeRuntime() ? "XeSS-FG 需要 8 位 SDR，建议启动前选好、避免局内热切换。" : "缺少 libxess_fg.dll 或 libxell.dll，请检查 Cinder\\bin。"), Theme.WarnText);
            else if (fgOn && al2 == "on")
                ShowStatus(UiLang.Tr("提示：开启帧生成时，AMD Anti-Lag 2 会在游戏运行时自动停用。"), Theme.InfoText);
        }

        string HardwareBasis()
        {
            var hw = hardware.Result;
            if (hw.Profile.IsUma) return hw.Profile.ShortSummary() + Environment.NewLine
                + UiLang.T("共享内存架构，预留显存不作为独显容量。", "UMA uses shared memory. Reserved memory is not a discrete VRAM budget.");
            return UiLang.Format("显存 {0} GiB  ·  内存 {1} GiB  ·  {2} 线程", "VRAM {0} GiB  ·  RAM {1} GiB  ·  {2} threads",
                hw.Vram > 0 ? hw.Vram.ToString() : "?", hw.Ram > 0 ? hw.Ram.ToString() : "?", hw.Threads > 0 ? hw.Threads.ToString() : "?")
                + Environment.NewLine + F10SettingsCatalog.NextPresetRequirements(hw.Vram, hw.Ram, hw.Threads);
        }

        void ConfigurePresetCard(PresetCard card)
        {
            GraphicsPreset p = F10SettingsCatalog.BuildRenderPreset(card.ResId);
            card.TitleText = p.Title;
            card.IsRecommended = p.ResId == hardware.Result.RecommendedId;
            card.TagText = card.IsRecommended ? UiLang.T("推荐", "Suggested") : p.Tag;
            card.RenderLine = p.RenderLine;
            card.SummaryLine = p.Summary;
            card.AccessibleName = p.Title + ", " + card.TagText;
            card.AccessibleDescription = p.Hint + (card.IsRecommended ? Environment.NewLine + HardwareBasis() : "");
            hints.SetToolTip(card, card.AccessibleDescription);
            card.Invalidate();
        }

        Form ReviewDialog(string title, int width, int height)
        {
            var dlg = new Form { Text = title, ClientSize = new Size(width, height), Font = Font,
                FormBorderStyle = FormBorderStyle.FixedDialog, MaximizeBox = false, MinimizeBox = false,
                StartPosition = FormStartPosition.CenterParent, BackColor = Theme.BgCanvas, ForeColor = Theme.InkPrimary };
            dlg.SuspendLayout();
            if (appIcon != null) dlg.Icon = appIcon;
            dlg.HandleCreated += delegate
            {
                NativeMethods.ApplyDarkTitleBar(dlg.Handle);
                NativeMethods.ApplyWindowIcons(dlg.Handle, appSmallIcon, appIcon);
            };
            return dlg;
        }

        // Keep the action row outside the scrolling region. Measure the actual
        // frame after DPI scaling so captions and borders count towards the cap.
        internal static void FitReview(Form dlg, Rectangle area)
        {
            int maxW = Math.Max(1, area.Width - 32);
            int maxH = Math.Max(1, area.Height - 32);
            if (dlg.Width > maxW || dlg.Height > maxH)
            {
                var actions = dlg.Controls.OfType<Button>().Where(b => b.Top >= dlg.ClientSize.Height * .7).OrderBy(b => b.Left).ToArray();
                var content = dlg.Controls.Cast<Control>().Except(actions).ToArray();
                dlg.SuspendLayout();
                try
                {
                    dlg.Size = new Size(Math.Min(maxW, dlg.Width + SystemInformation.VerticalScrollBarWidth),
                        Math.Min(maxH, dlg.Height));
                    int rowTop = dlg.ClientSize.Height - 12;
                    int right = dlg.ClientSize.Width - 12;
                    int rowHeight = actions.Length == 0 ? 0 : actions.Max(b => b.Height);
                    rowTop -= rowHeight;
                    foreach (Button button in actions.Reverse())
                    {
                        button.Width = Math.Max(1, Math.Min(button.Width, dlg.ClientSize.Width - 24));
                        if (right - button.Width < 12)
                        {
                            rowTop -= rowHeight + 6;
                            right = dlg.ClientSize.Width - 12;
                        }
                        button.Location = new Point(right - button.Width, rowTop);
                        right = button.Left - 8;
                    }
                    var viewport = new DoubleBufferedPanel { AutoScroll = true,
                        Bounds = new Rectangle(0, 0, dlg.ClientSize.Width, Math.Max(1, rowTop - 8)) };
                    dlg.Controls.Add(viewport);
                    viewport.Controls.AddRange(content);
                }
                finally { dlg.ResumeLayout(true); }
            }
            dlg.StartPosition = FormStartPosition.Manual;
            dlg.Location = new Point(area.Left + (area.Width - dlg.Width) / 2, area.Top + (area.Height - dlg.Height) / 2);
        }

        DialogResult ShowReview(Form dlg)
        {
            dlg.AutoScaleDimensions = new SizeF(96F, 96F);
            dlg.AutoScaleMode = AutoScaleMode.Dpi;
            dlg.ResumeLayout(true);
            FitReview(dlg, Screen.FromControl(this).WorkingArea);
            return dlg.ShowDialog(this);
        }

        sealed class PresetChange
        {
            public string Key, Before, After;
            public bool Manual, Protected, Keep;
            public int Group { get { return Protected ? 0 : Manual ? 1 : After == "default" ? 3 : 2; } }
        }

        List<PresetChange> PresetChanges(GraphicsPreset target)
        {
            string current = GetComboValue(consolePreset, "default");
            bool clean = IsCleanShadowsEffective();
            var prior = F10SettingsCatalog.BuildRenderPreset(ConsolePresetValues.Contains(current) ? current : "default")
                .Values().ToDictionary(kv => kv.Key, kv => kv.Value);
            // No provenance in settings.ini. Recognize both shipped deltas without
            // treating a lone custom water dimension as the old PS5 pair.
            bool oldWater = current == "ps5" && GetSettingValue("water_reflection_res_x") == "1024"
                && GetSettingValue("water_reflection_res_y") == "512";
            var changes = new List<PresetChange>();
            foreach (var kv in target.Values())
            {
                string key = kv.Key;
                string before = GetSettingValue(key);
                string after = EffectivePresetValue(target.ResId, clean, key, kv.Value);
                if (string.Equals(before, after, StringComparison.OrdinalIgnoreCase)) continue;
                bool legacy = (oldWater && (key == "water_reflection_res_x" || key == "water_reflection_res_y"))
                    || (current == "ps5" && key == "local_shadow_quality" && before == "medium")
                    || (current == F10SettingsCatalog.ProId && key == "rt_local_shadows" && before == "medium");
                bool manual = IsSettingModified(key) && !legacy && !string.Equals(before, prior[key], StringComparison.OrdinalIgnoreCase);
                bool guard = clean && target.ResId == F10SettingsCatalog.ProId && key == "rt_local_shadows";
                changes.Add(new PresetChange { Key = key, Before = before, After = after,
                    Manual = manual, Protected = guard, Keep = manual && !guard });
            }
            return changes;
        }

        bool ReviewPreset(GraphicsPreset preset, List<PresetChange> changes, bool changeBase)
        {
            string profile = preset.ConsoleBase == "default" ? (mode.SelectedIndex == 0 ? "series-s" : "series-x") : preset.ConsoleBase;
            string source = GetComboValue(consolePreset, "default");
            string from = source == "default" ? UiLang.T("默认", "Default") + " (" + BaseName(PictureBase()) + ")" : BaseName(source);
            string to = preset.ConsoleBase == "default" ? preset.Title + " (" + BaseName(profile) + ")" : preset.Title;
            int listHeight = Math.Min(316, Math.Max(84, changes.Count * 34 + changes.Select(c => c.Group).Distinct().Count() * 30 + 16));
            using (var tips = new ToolTip())
            using (var dlg = ReviewDialog(UiLang.T("画质方案 · 应用预览", "Graphics preset · Preview"), 768, listHeight + 196))
            {
                dlg.Name = "PresetReview";
                LabelAt(dlg, UiLang.T("画质底座  ", "Base  ") + (changeBase ? from + "  →  " : "") + to,
                    20, 12, 728, 28, Theme.InkPrimary).Font = fontHeading;
                LabelAt(dlg, UiLang.T("默认值随目标底座。开启「保留」可跳过该项，疑似手调项已预选。",
                    "Defaults follow the target base. Keep skips a change and is on for possible edits."),
                    20, 43, 728, 24, Theme.InkSecondary);
                var list = new Panel { AutoScroll = true, BackColor = Theme.BgSurface, Bounds = new Rectangle(18, 78, 732, listHeight) };
                dlg.Controls.Add(list);
                var apply = ButtonAt(dlg, "", 577, listHeight + 139, 173, 38, ButtonTone.Primary, ButtonGlyph.None,
                    delegate { dlg.DialogResult = DialogResult.OK; }, false);
                apply.Name = "ApplyPreset";
                dlg.CancelButton = ButtonAt(dlg, UiLang.T("取消", "Cancel"), 445, listHeight + 139, 120, 38, ButtonTone.Secondary,
                    ButtonGlyph.None, delegate { dlg.DialogResult = DialogResult.Cancel; }, false);
                Action update = delegate
                {
                    int count = changes.Count(c => !c.Keep) + (changeBase ? 1 : 0);
                    apply.Enabled = count > 0;
                    apply.Text = UiLang.Format("应用 {0} 项", count == 1 ? "Apply 1 change" : "Apply {0} changes", count);
                };
                int y = 6;
                foreach (var group in changes.GroupBy(c => c.Group).OrderBy(g => g.Key))
                {
                    string title = group.Key == 0 ? UiLang.T("阴影保护 · 锁定低档", "Shadow protection · Low required")
                        : group.Key == 1 ? UiLang.T("可能的手调项 · 请核对", "Possible manual edits · Review")
                        : group.Key == 2 ? UiLang.T("修改", "Changes") : UiLang.T("恢复默认", "Reset to default");
                    LabelAt(list, title + "  ·  " + group.Count(), 14, y, 690, 28, group.Key == 1 ? Theme.WarnText : Theme.Accent).Font = fontBold;
                    y += 30;
                    foreach (var row in group)
                    {
                        var def = AllSettingDefs[row.Key];
                        string before = AdviceLabel(row.Key, row.Before);
                        string after = row.After == "default" ? UiLang.Format("默认（{0}）", "Default ({0})", DefaultDetail(def, profile))
                            : AdviceLabel(row.Key, row.After);
                        var label = LabelAt(list, def.Label, 14, y, 235, 32, Theme.InkPrimary);
                        label.AutoEllipsis = true;
                        var delta = LabelAt(list, before + "  →  " + after, 251, y, 354, 32, Theme.InkSecondary);
                        delta.AutoEllipsis = true;
                        delta.Font = fontSmall;
                        label.AccessibleDescription = delta.AccessibleDescription = row.Key + "   " + row.Before + " → " + row.After;
                        tips.SetToolTip(label, label.AccessibleDescription);
                        tips.SetToolTip(delta, delta.AccessibleDescription);
                        if (!row.Protected)
                        {
                            var keep = new DarkToggle { Checked = row.Keep, Name = row.Key, Font = fontSmall,
                                AccessibleName = UiLang.T("保留 ", "Keep ") + def.Label };
                            CheckAt(list, keep, UiLang.T("保留", "Keep"), 611, y + 1, 99);
                            keep.CheckedChanged += delegate { row.Keep = keep.Checked; update(); };
                        }
                        y += 34;
                    }
                }
                if (changes.Count == 0)
                    LabelAt(list, UiLang.T("仅切换底座，继承的画质可能变化。", "Only the base changes. Inherited quality can differ."), 14, 12, 680, 32, Theme.InkPrimary);
                LabelAt(dlg, UiLang.T("保留输出、超分、帧生成和运行项。保存前可撤销，重启游戏生效。",
                    "Output, upscaling, FG and runtime options stay unchanged. Undo before saving. Restart to apply."),
                    20, listHeight + 87, 728, 36, Theme.InkSecondary).Font = fontSmall;
                update();
                return ShowReview(dlg) == DialogResult.OK;
            }
        }

        bool ApplyRenderPreset(string resId, bool preview)
        {
            GraphicsPreset preset = F10SettingsCatalog.BuildRenderPreset(resId);
            bool changeBase = GetComboValue(consolePreset, "default") != preset.ConsoleBase;
            var changes = PresetChanges(preset);
            if (!changeBase && changes.Count == 0)
            {
                if (preview) ShowStatus(UiLang.Format("已匹配 {0}", "Already matches {0}", preset.Title), Theme.Accent);
                return false;
            }
            if (preview)
            {
                if (!ReviewPreset(preset, changes, changeBase)) return false;
                changes.RemoveAll(c => c.Keep);
            }
            if (!changeBase && changes.Count == 0) return false;
            SavePresetSnapshot();
            lastPresetSnapshot.PictureKeys = new HashSet<string>(changes.Select(c => c.Key));
            if (changeBase) lastPresetSnapshot.OptionKeys.Add("console_preset");
            bool prevLoading = loading;
            loading = true;
            try
            {
                foreach (var row in changes)
                {
                    SetSettingComboValue(row.Key, row.After);
                    SetSettingDirty(row.Key);
                    UpdateSettingRowAppearance(row.Key);
                }
                if (changeBase)
                {
                    SetComboByValue(consolePreset, preset.ConsoleBase);
                    dirtyOptionKeys.Add("console_preset");
                }
            }
            finally { loading = prevLoading; }

            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1] && pictureModifiedOnly != null && pictureModifiedOnly.Checked) ReflowPictureGroups();
            if (tabBuilt[2]) ApplyUntestedFilter();
            string name = IsRenderPresetMatched(resId) ? preset.Title : UiLang.T("自定义 · ", "Custom · ") + BaseName(PictureBase());
            if (preview) ShowStatus(UiLang.Format("已选择「{0}」。保存后重启游戏生效。", "Selected {0}. Save and restart the game.", name), Theme.Accent);
            return true;
        }

        string PictureBase()
        {
            string selected = GetComboValue(consolePreset, "default");
            return selected == "default" ? (mode.SelectedIndex == 0 ? "series-s" : "series-x") : selected;
        }

        static string BaseName(string profile)
        {
            switch (profile)
            {
                case "series-s": return "Series S";
                case "series-x": return "Series X";
                case "ps5-pro": return "PS5 Pro";
                case "ps5": return "PS5";
                default: return profile;
            }
        }

        // Only the two less common bases need local evidence. Read the first
        // settings block, never the list of user overrides or a different base.
        readonly Dictionary<string, Dictionary<string, string>> observedDefaults =
            new Dictionary<string, Dictionary<string, string>>();

        static Dictionary<string, string> ReadObservedDefaults(string logs, string profile)
        {
            var result = new Dictionary<string, string>();
            var paths = new List<string> { Path.Combine(logs, "play.log") };
            try
            {
                string sessions = Path.Combine(logs, "sessions");
                if (Directory.Exists(sessions))
                    paths.AddRange(Directory.EnumerateFiles(sessions, "play-*.log")
                        .OrderByDescending(p => p, StringComparer.Ordinal).Take(16));
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            foreach (string path in paths)
            {
                if (!File.Exists(path)) continue;
                try
                {
                    using (var file = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                    using (var reader = new StreamReader(file))
                    {
                        string actual = null;
                        bool retail = false;
                        const string marker = "settings       the title's own values: ";
                        for (int i = 0; i < 96; i++)
                        {
                            string line = reader.ReadLine();
                            if (line == null) break;
                            if (line == "build          Xbox Series master (b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93)") retail = true;
                            if (line == "console        Xbox Series S") actual = "series-s";
                            if (line.StartsWith("console preset ", StringComparison.Ordinal))
                                actual = line.Substring("console preset ".Length).Split(' ')[0];
                            if (!line.StartsWith(marker, StringComparison.Ordinal)) continue;
                            if (!retail || actual != profile) break;
                            foreach (string pair in line.Substring(marker.Length).Split(','))
                            {
                                string[] parts = pair.Trim().Split('=');
                                if (parts.Length == 2) result[parts[0]] = parts[1];
                            }
                            if (result.Count > 0) return result;
                        }
                    }
                }
                catch (IOException) { }
                catch (UnauthorizedAccessException) { }
            }
            return result;
        }

        void RefreshDefaultLabels()
        {
            string profile = PictureBase();
            if ((profile == "series-s" || profile == "ps5") && !observedDefaults.ContainsKey(profile)
                && (advancedValueHeader != null || settingCombos.Count != 0))
                observedDefaults[profile] = ReadObservedDefaults(Path.Combine(CinderRoot, "logs"), profile);
            RefreshGraphicsRisk();
            if (presetContext.Parent != null)
            {
                var disabled = new List<string>();
                if (optRtReflections.Checked) disabled.Add(UiLang.T("反射", "reflections"));
                if (optRtLighting.Checked) disabled.Add(UiLang.T("照明", "lighting"));
                if (optRtShadows.Checked) disabled.Add(UiLang.T("阴影", "shadows"));
                string rt = disabled.Count == 0 ? UiLang.T("未禁用光追", "No RT overrides")
                    : UiLang.T("已禁用光追 ", "RT disabled for ") + string.Join(" / ", disabled);
                presetContext.Text = UiLang.T("底座 ", "Base ") + BaseName(profile)
                    + UiLang.T("    ·    独立设置    GPU 池 ", "    ·    Independent    GPU pools ")
                    + (optGpuPools.Checked ? UiLang.T("自适应", "Auto") : UiLang.T("关", "Off"))
                    + "    ·    " + rt + UiLang.T("    ·    太阳阴影增强 ", "    ·    Sun boost ")
                    + (optSunAtlas.Checked ? UiLang.T("开", "On") : UiLang.T("关", "Off"));
                hints.SetToolTip(presetContext, presetContext.Text + Environment.NewLine +
                    UiLang.T("在「进阶画质」顶部调整这五个开关，切换方案不会修改它们。", "Change these five switches in Advanced Graphics. Presets keep their values."));
            }
            if (advancedValueHeader != null)
                advancedValueHeader.Text = UiLang.Format("当前值 · 默认档位来自 {0}", "Current value · {0} defaults", BaseName(profile));
            if (untestedListView != null) untestedListView.Invalidate();
            foreach (var combo in settingCombos.Values)
                if (GetComboValue(combo, "") == "default") combo.Invalidate();
        }

        string DefaultLabel(SettingDef def)
        {
            return UiLang.Format("默认（{0}）", "Default ({0})", DefaultDetail(def));
        }

        string DefaultDetail(SettingDef def, string profile = null)
        {
            bool external = !GetSettingValue("upscaler").Equals("off", StringComparison.OrdinalIgnoreCase);
            switch (def.Key)
            {
                case "language": return UiLang.T("跟随系统", "System language");
                case "hud_placement": return mode.SelectedIndex == 1 && EffectiveResolution() == "5120x2160"
                    ? UiLang.T("贴近屏幕边缘", "Screen edges") : UiLang.T("居中", "Centered");
                case "hud_scale": return "100%";
                case "hdr_paper_white": return UiLang.T("150 尼特", "150 nits");
                case "hdr_peak_nits": return UiLang.T("显示器上报", "Display EDID");
                case "upscaler": return isRadeon ? UiLang.T("优先 FSR", "Prefer FSR") : UiLang.T("DLSS 优先，其次 FSR", "DLSS, then FSR");
                case "frame_generator": return isRadeon ? "FSR" : UiLang.T("DLSS 优先，其次 FSR", "DLSS, then FSR");
                case "upscaler_mode": return UiLang.T("性能 · 0.5×", "Performance · 0.5×");
                case "upscaler_sharpening": case "frame_generation": case "hdr":
                case "antilag2": case "first_person": case "weather_fix":
                case "nvapi_cvv": case "keep_graphics_pipelines": return UiLang.T("关", "Off");
                case "reflex": return UiLang.T("开，限支持的显卡", "On where supported");
                case "texture_detail": return UiLang.T("完整", "Full");
                case "exposure": return "0.0 EV";
                case "fov_third_on_foot": case "fov_third_vehicle":
                case "fov_first_on_foot": case "fov_first_vehicle": return UiLang.T("游戏原始视野", "Game camera FOV");
                case "vignette": case "film_grain": case "lens_flares": return UiLang.T("开，跟随游戏", "On, game-controlled");
                case "heat_haze": return heatHaze.Checked ? UiLang.T("开", "On") : UiLang.T("关，启动设置锁定", "Off, disabled at launch");
                case "ped_density": case "traffic_density": case "parked_density": return "100%";
                case "taa": if (external && !keepNativeTaa) return UiLang.T("0，超分时关闭", "0, off with upscaling"); break;
            }
            profile = profile ?? PictureBase();
            string raw = NativePictureDefaults.Lookup(profile, def.Key);
            Dictionary<string, string> values;
            string observed;
            if (observedDefaults.TryGetValue(profile, out values) && values.TryGetValue(def.Key, out observed)
                && (observed == "custom" || def.Choices.Any(choice => choice.Value == observed && observed != "default")))
                raw = observed;
            // Some native presets use numbers between the selectable steps.
            double numeric;
            if (raw != null && double.TryParse(raw, NumberStyles.Float, CultureInfo.InvariantCulture, out numeric)
                && !def.Choices.Any(c => c.Value == raw)) return raw;
            if (raw == "custom") return UiLang.T("自定义", "Custom");
            foreach (var choice in def.Choices)
                if (choice.Value != "default" && choice.Value == raw) return choice.Display;
            return UiLang.Format("跟随 {0}，未记录", "{0}, not recorded", BaseName(profile));
        }

        void UpdateLivePipelinePreview()
        {
            RefreshDefaultLabels();
            string res = EffectiveResolution().ToLowerInvariant();
            string up = GetSettingValue("upscaler").ToLowerInvariant();
            string upMode = GetSettingValue("upscaler_mode").ToLowerInvariant();
            string fg = GetSettingValue("frame_generation");
            string fgGen = GetSettingValue("frame_generator");

            int outW, outH, renW, renH, loadPct;
            double scale;
            bool explicitRes = F10SettingsCatalog.TryComputeInternalRender(res, up, upMode, out outW, out outH, out renW, out renH, out scale, out loadPct);

            string outText = explicitRes ? (outW + "×" + outH) : (mode.SelectedIndex == 1 ? UiLang.T("Series X 默认", "Series X Default") : UiLang.T("Series S 默认", "Series S Default"));
            string upName = up == "off" ? UiLang.T("游戏自带", "Built-in") : (up == "default" ? UiLang.T("自动超分", "Auto Upscale") : (up == "xess" ? (HasXeSrRuntime() ? "XeSS" : UiLang.T("XeSS(缺DLL)", "XeSS (No DLL)")) : up.ToUpperInvariant()));
            string upModeCn = up == "off" ? "" : F10SettingsCatalog.GetUpscalerModeLabel(upMode);
            string upFull = string.IsNullOrEmpty(upModeCn) ? upName : (upName + " " + upModeCn);
            string fgNorm = (fg ?? "default").Trim().ToLowerInvariant();
            string fgGenNorm = (fgGen ?? "default").Trim().ToLowerInvariant();
            int fgMult = 1;
            if (fgNorm == "2x") fgMult = 2;
            else if (fgNorm == "3x") fgMult = 3;
            else if (fgNorm == "4x") fgMult = 4;
            else if (fgNorm == "5x") fgMult = 5;
            else if (fgNorm == "6x") fgMult = 6;
            bool isHdr = string.Equals(GetSettingValue("hdr"), "on", StringComparison.OrdinalIgnoreCase);
            bool xeUnavailable = fgMult > 1 && fgGenNorm == "xess" && (isHdr || !HasXeRuntime());
            bool unavailable = xeUnavailable || (isRadeon && fgMult > 1 && fgGenNorm == "dlss");
            if (up == "off" || unavailable) fgMult = 1;
            if (fgMult > 1 && fgGenNorm == "xess")
            {
                fgMult = xefgUnlock.Checked && xefgMult.SelectedIndex > 0
                    ? int.Parse(XefgMultValues[xefgMult.SelectedIndex], CultureInfo.InvariantCulture) : 2;
                fgNorm = fgMult.ToString(CultureInfo.InvariantCulture) + "x";
            }
            bool fgCapped = (fgGenNorm == "fsr" || fgGenNorm == "ditto") && fgMult > 2;
            int effectiveFgMult = fgCapped ? 2 : fgMult;
            string fgLabel = fgCapped ? UiLang.T("2x(上限)", "2x (cap)") : fgNorm;
            string proxySuffix = fgGenNorm == "fsr" && fsrProxy.Checked
                ? (isHdr ? UiLang.T(" 手动", " Manual") : displayMode.SelectedIndex == Array.IndexOf(DisplayModeValues, "borderless") ? UiLang.T(" 优先代理", " Proxy") : UiLang.T(" 视窗口而定", " Window-dep")) : "";
            string fgText = fgMult <= 1
                ? (xeUnavailable ? UiLang.T("XeSS-FG 不可用", "XeSS-FG Unavailable") : unavailable ? UiLang.T("DLSS 插帧不可用", "DLSS FG Unavailable") : UiLang.T("无帧生成", "No Frame Gen"))
                : ((fgGenNorm == "default" ? UiLang.T("自动", "Auto") : fgGenNorm == "xess" ? "XeSS-FG" : fgGen.ToUpperInvariant()) + " " + fgLabel + proxySuffix);
            bool knownSize = explicitRes && (up == "fsr" || up == "dlss" || up == "xess" || up == "dittosr") && upModeCn.Length > 0;
            string internalSize = knownSize ? renW + "×" + renH : UiLang.T("运行时决定", "Runtime Auto");
            if (tabBuilt[1] && pipelinePreviewMain != null)
            {
                pipelinePreviewMain.Text = outText + UiLang.T("   /   内部 ", "   /   Internal ") + internalSize + "   /   " + upFull
                    + "   /   " + fgText;
                hints.SetToolTip(pipelinePreviewMain, pipelinePreviewMain.Text + Environment.NewLine + UiLang.Tr("代理需要 SDR、合适的显示区域及兼容驱动，实际路径以 play.log 为准。"));
            }
            if (tabBuilt[1] && pipelineLoadBadge != null)
            {
                pipelineLoadBadge.Text = knownSize ? UiLang.Format("相对 1440p  ·  {0}%", "vs 1440p  ·  {0}%", loadPct) : UiLang.Tr("动态配置");
                hints.SetToolTip(pipelineLoadBadge, UiLang.Tr("内部像素数相对于 2560×1440 的比例，不能直接推算帧率。"));
                if (!knownSize || loadPct <= 60)
                {
                    pipelineLoadBadge.PillBackColor = Theme.AccentSoft;
                    pipelineLoadBadge.PillForeColor = Theme.Accent;
                    pipelineLoadBadge.PillBorderColor = Theme.AccentBorder;
                }
                else if (loadPct <= 95)
                {
                    pipelineLoadBadge.PillBackColor = Theme.InfoBg;
                    pipelineLoadBadge.PillForeColor = Theme.InfoText;
                    pipelineLoadBadge.PillBorderColor = Theme.BorderControl;
                }
                else
                {
                    pipelineLoadBadge.PillBackColor = Theme.WarnBg;
                    pipelineLoadBadge.PillForeColor = Theme.WarnText;
                    pipelineLoadBadge.PillBorderColor = Theme.WarnBorder;
                }
                pipelineLoadBadge.Invalidate();
            }

            string current = UiLang.T("自定义", "Custom");
            for (int i = 0; i < quickPresets.Count; i++)
            {
                string id = F10SettingsCatalog.RenderPresetIds[i];
                bool match = IsRenderPresetMatched(id);
                if (match) current = F10SettingsCatalog.BuildRenderPreset(id).Title;
                ButtonTone tone = match ? ButtonTone.Primary : ButtonTone.Secondary;
                if (quickPresets[i].Tone != tone)
                {
                    quickPresets[i].Tone = tone;
                    quickPresets[i].Invalidate();
                }
                PresetCard card = presetCards.Find(c => c.ResId == id);
                if (card != null) card.Selected = match;
            }
            string baseName = BaseName(PictureBase());
            heroSummaryTitle.Text = UiLang.T("画质 ", "Graphics ") + current;
            if (current != baseName) heroSummaryTitle.Text += UiLang.T("  ·  底座 ", "  ·  Base ") + baseName;
            hints.SetToolTip(heroSummaryTitle, heroSummaryTitle.Text);
            string summary = (explicitRes ? outText : UiLang.T("主机默认", "Console Default")) + " · " + upFull + " · " + fgText;
            heroSummarySub.Text = summary;
            heroSummarySub.AutoEllipsis = true;
            hints.SetToolTip(heroSummarySub, heroSummarySub.Text + UiLang.T(" · 内部 ", " · Internal ") + internalSize + Environment.NewLine
                + UiLang.Format("{0}历史热管线常驻。实际帧生成路径以日志为准。", "Warm pipeline retention: {0}. Check play.log for the active frame gen path.",
                    lowRamGuard.Checked ? UiLang.T("禁用", "Disabled") : UiLang.T("允许", "Enabled")));
        }

        void BuildControlsPage(Panel page)
        {
            CardPanel topCard = Card(page, 24, 12, 888, 224);
            LabelAt(topCard, "鼠标、视角与驾驶", 20, 12, 218, 26, Theme.InkPrimary).Font = fontHeading;
            CheckAt(topCard, keyPedals, "渐进油门与刹车", 242, 8, 176);
            BindTip(keyPedals, "开启键盘驾驶后生效。油门约 400 毫秒、刹车约 200 毫秒到满，松开立即归零。", "Requires keyboard driving. Full gas in 400 ms and braking in 200 ms. Release resets immediately.");
            keyPedals.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("key_pedals"); MarkUnsaved(); } };
            Action pedalAvailability = delegate {
                keyPedals.Enabled = input.SelectedIndex <= 1 && GetComboValue(ctrlKeyboardDriving, "0") == "1";
            };
            ctrlKeyboardDriving.SelectedIndexChanged += delegate { pedalAvailability(); };
            input.SelectedIndexChanged += delegate { pedalAvailability(); };
            pedalAvailability();
            PlaceLabel(topCard, ctrlFileStatusLabel, "", 420, 13, 448, 22, Theme.InkMuted);
            ctrlFileStatusLabel.Font = fontSmall;
            ctrlFileStatusLabel.TextAlign = ContentAlignment.MiddleRight;
            UpdateControlsFileStatusLabel();

            int[] colX = { 20, 308, 596 };
            int colW = 272;

            BuildStackedCombo(topCard, "键位预设", colX[0], 40, colW, ctrlProfile, F10SettingsCatalog.ControlProfileChoices.Cast<object>().ToArray());
            BuildStackedCombo(topCard, "鼠标灵敏度", colX[1], 40, colW, ctrlSensitivity, F10SettingsCatalog.SensitivityChoices.Cast<object>().ToArray());
            BuildStackedCombo(topCard, "反转鼠标 Y 轴", colX[2], 40, colW, ctrlInvertY, F10SettingsCatalog.BinaryZeroOneChoices.Cast<object>().ToArray());

            BuildStackedCombo(topCard, "反转鼠标滚轮", colX[0], 100, colW, ctrlWheelInvert, F10SettingsCatalog.BinaryZeroOneChoices.Cast<object>().ToArray());
            BuildStackedCombo(topCard, "驾驶镜头回正", colX[1], 100, colW, ctrlAutoCenter, F10SettingsCatalog.AutoCenterChoices.Cast<object>().ToArray());
            BuildStackedCombo(topCard, "键盘驾驶", colX[2], 100, colW, ctrlKeyboardDriving, F10SettingsCatalog.BinaryZeroOneChoices.Cast<object>().ToArray());

            BuildStackedCombo(topCard, "瞄准灵敏度倍率", colX[0], 160, colW, ctrlAdsSensitivity, F10SettingsCatalog.AdsSensitivityChoices.Cast<object>().ToArray());
            BuildStackedCombo(topCard, "徒手左键近战", colX[1], 160, colW, ctrlLmbMelee, F10SettingsCatalog.BinaryZeroOneChoices.Cast<object>().ToArray());
            BuildStackedCombo(topCard, "鼠标控制飞行", colX[2], 160, colW, ctrlFlightMouse, F10SettingsCatalog.BinaryZeroOneChoices.Cast<object>().ToArray());

            ctrlProfile.SelectedIndexChanged += delegate
            {
                if (loading) return;
                SettingChoice choice = ctrlProfile.SelectedItem as SettingChoice;
                if (choice == null) return;
                controlValues["profile"] = choice.Value;
                if (choice.Value == "modern" || choice.Value == "classic")
                    ApplyControlPreset(choice.Value);
                controlsDirty = true;
                MarkUnsaved();
                UpdateSummaryBadges();
            };
            ctrlSensitivity.SelectedIndexChanged += delegate { if (!loading) { controlValues["sensitivity"] = GetComboValue(ctrlSensitivity, "1.0"); controlsDirty = true; MarkUnsaved(); } };
            ctrlInvertY.SelectedIndexChanged += delegate { if (!loading) { controlValues["invert_y"] = GetComboValue(ctrlInvertY, "0"); controlsDirty = true; MarkUnsaved(); } };
            ctrlWheelInvert.SelectedIndexChanged += delegate { if (!loading) { controlValues["wheel_invert"] = GetComboValue(ctrlWheelInvert, "0"); controlsDirty = true; MarkUnsaved(); } };
            ctrlAutoCenter.SelectedIndexChanged += delegate { if (!loading) { controlValues["vehicle_auto_center"] = GetComboValue(ctrlAutoCenter, "1"); controlsDirty = true; MarkUnsaved(); } };
            ctrlKeyboardDriving.SelectedIndexChanged += delegate { if (!loading) { controlValues["keyboard_driving"] = GetComboValue(ctrlKeyboardDriving, "0"); controlsDirty = true; MarkUnsaved(); } };
            ctrlAdsSensitivity.SelectedIndexChanged += delegate { if (!loading) { controlValues["ads_sensitivity"] = GetComboValue(ctrlAdsSensitivity, "1.0"); controlsDirty = true; MarkUnsaved(); } };
            ctrlLmbMelee.SelectedIndexChanged += delegate { if (!loading) { controlValues["lmb_melee"] = GetComboValue(ctrlLmbMelee, "0"); controlsDirty = true; MarkUnsaved(); } };
            ctrlFlightMouse.SelectedIndexChanged += delegate { if (!loading) { controlValues["flight_mouse"] = GetComboValue(ctrlFlightMouse, "0"); controlsDirty = true; MarkUnsaved(); } };

            CardPanel bindCard = Card(page, 24, 248, 888, 340);

            var filterHdr = new DoubleBufferedPanel
            {
                BackColor = Theme.BgSurfaceAlt,
                Bounds = new Rectangle(1, 1, 886, 48),
                TabStop = false
            };
            filterHdr.Paint += delegate(object sender, PaintEventArgs e)
            {
                using (var pen = new Pen(Theme.BorderSubtle, 1f))
                    e.Graphics.DrawLine(pen, 0, filterHdr.Height - 1, filterHdr.Width, filterHdr.Height - 1);
            };
            bindCard.Controls.Add(filterHdr);

            filterHdr.Controls.Add(ctrlSearchBox);
            ctrlSearchBox.Font = Font;
            ctrlSearchBox.SetBounds(14, 9, 300, 30);
            ctrlSearch.TextChanged += delegate { ApplyControlsFilter(); };

            string[] ctrlCats = { "全部", "基础与战斗", "载具", "飞行" };
            int[] ctrlWidths = { 56, 112, 74, 64 };
            int cx = 328;
            for (int i = 0; i < ctrlCats.Length; i++)
            {
                string cat = ctrlCats[i];
                int cw = ctrlWidths[i];
                var chip = new FilterChip
                {
                    Text = UiLang.Tr(cat),
                    ValueTag = cat,
                    Font = fontSmall,
                    Selected = cat == selectedCtrlCategory,
                    Bounds = new Rectangle(cx, 10, cw, 28)
                };
                BindText(chip, cat);
                chip.Click += delegate
                {
                    selectedCtrlCategory = cat;
                    for (int j = 0; j < ctrlCategoryChips.Count; j++)
                        ctrlCategoryChips[j].Selected = ctrlCategoryChips[j].ValueTag == cat;
                    ApplyControlsFilter();
                };
                filterHdr.Controls.Add(chip);
                ctrlCategoryChips.Add(chip);
                cx += cw + 8;
            }

            PlaceLabel(filterHdr, ctrlVisibleLabel, UiLang.Format("显示 {0} / {1} 项", "Showing {0} / {1}", 40, 40), 730, 9, 140, 30, Theme.InkMuted);
            ctrlVisibleLabel.Font = fontSmall;
            ctrlVisibleLabel.TextAlign = ContentAlignment.MiddleRight;

            ctrlScrollPanel = new DarkScrollPanel(886)
            {
                BackColor = Theme.BgSurface,
                Bounds = new Rectangle(1, 49, 886, 290),
                TabStop = false
            };
            bindCard.Controls.Add(ctrlScrollPanel);
            controlsEmpty = LabelAt(ctrlScrollPanel.ContentHost, "没有匹配的键位，试试其他动作或按键。", 12, 72, 848, 38, Theme.InkSecondary);
            controlsEmpty.TextAlign = ContentAlignment.MiddleCenter;
            controlsEmpty.Visible = false;

            foreach (ControlBindDef def in F10SettingsCatalog.ControlBindings)
            {
                string cat = F10SettingsCatalog.GetControlCategory(def.Key);
                var row = new DoubleBufferedPanel
                {
                    BackColor = Theme.BgSurface,
                    Size = new Size(854, 42),
                    TabStop = false
                };
                ctrlScrollPanel.ContentHost.Controls.Add(row);
                row.Enter += delegate { ctrlScrollPanel.BringRowIntoView(row); };

                var catBadge = new PillBadge
                {
                    Text = UiLang.Tr(cat),
                    Font = fontMicro,
                    PillBackColor = Theme.BgField,
                    PillForeColor = Theme.InkSecondary,
                    PillBorderColor = Theme.BorderSubtle
                };
                catBadge.SetBounds(12, 10, 82, 22);
                row.Controls.Add(catBadge);

                Label lbl = new Label();
                PlaceLabel(row, lbl, def.Label, 100, 5, 216, 32, Theme.InkPrimary);
                lbl.AutoEllipsis = true;
                lbl.BackColor = Color.Transparent;

                var boxWrap = new DarkTextBox(def.Label, UiLang.Tr("未绑定 (none)"), "");
                boxWrap.Font = Font;
                boxWrap.SetBounds(324, 6, 336, 30);
                row.Controls.Add(boxWrap);

                ControlBindDef capBindDef = def;
                string capBindCat = cat;
                RegisterLang(delegate
                {
                    catBadge.Text = UiLang.Tr(capBindCat);
                    catBadge.Invalidate();
                    lbl.Text = capBindDef.Label;
                    hints.SetToolTip(lbl, capBindDef.Description + "  [" + capBindDef.Key + "]");
                    boxWrap.Inner.AccessibleName = capBindDef.Label;
                    boxWrap.Inner.Placeholder = UiLang.Tr("未绑定 (none)");
                    boxWrap.Inner.Invalidate();
                });

                TextBox box = boxWrap.Inner;
                string bindKey = def.Key;
                box.TextChanged += delegate
                {
                    if (loading) return;
                    string raw = (box.Text ?? "").Trim();
                    controlValues[bindKey] = raw.Length > 0 ? TranslateBinding(raw, true) : "none";
                    controlValues["profile"] = "custom";
                    controlsDirty = true;
                    SetComboByValue(ctrlProfile, "custom");
                    MarkUnsaved();
                    UpdateSummaryBadges();
                };
                ctrlBindBoxes[def.Key] = box;

                ControlBindDef capturedDef = def;
                TextBox capturedBox = box;
                ButtonAt(row, "捕获按键", 672, 6, 104, 30, ButtonTone.Secondary, ButtonGlyph.None, () => CaptureKeyFor(capturedDef, capturedBox), false);
                ButtonAt(row, "清空", 784, 6, 58, 30, ButtonTone.Ghost, ButtonGlyph.None, () =>
                {
                    capturedBox.Text = "none";
                    ShowStatus(UiLang.T("已清空按键：", "Cleared binding: ") + capturedDef.Label, Theme.InkSecondary);
                }, false);

                ctrlBindRows.Add(new ControlBindRow { Def = def, Category = cat, RowPanel = row, Box = box });
            }

        }

        void ApplyControlsFilter()
        {
            if (ctrlScrollPanel == null) return;
            string query = (ctrlSearch.Text ?? "").Trim();
            NativeMethods.SetRedraw(ctrlScrollPanel, false);
            ctrlScrollPanel.SuspendLayout();
            ctrlScrollPanel.ContentHost.SuspendLayout();
            int visibleCount = 0;
            try
            {
                ctrlScrollPanel.BeginRows();
                ctrlScrollPanel.ScrollToTop();
                float scale = uiScale;
                int padX = Math.Max(2, (int)Math.Round(4 * scale));
                int rowGap = Math.Max(1, (int)Math.Round(1 * scale));
                int y = padX;
                for (int i = 0; i < ctrlBindRows.Count; i++)
                {
                    ControlBindRow row = ctrlBindRows[i];
                    bool match = selectedCtrlCategory == "全部" || row.Category == selectedCtrlCategory;
                    if (match && query.Length > 0)
                    {
                        bool inLabel = row.Def.Label.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0
                            || row.Def.LabelZh.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0;
                        bool inKey = row.Def.Key.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0;
                        bool inVal = (row.Box.Text ?? "").IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0;
                        if (!inLabel && !inKey && !inVal) match = false;
                    }
                    if (!match) row.RowPanel.Visible = false;
                    if (match)
                    {
                        row.RowPanel.BackColor = (visibleCount % 2 == 1) ? Theme.BgRowAlt : Theme.BgSurface;
                        row.RowPanel.Location = new Point(padX, y);
                        ctrlScrollPanel.IncludeRow(row.RowPanel);
                        y += row.RowPanel.Height + rowGap;
                        visibleCount++;
                    }
                }
                ctrlScrollPanel.ContentHeight = y + Math.Max(4, (int)Math.Round(6 * scale));
                controlsEmpty.Visible = visibleCount == 0;
                ctrlVisibleLabel.Text = UiLang.Format("显示 {0} / {1} 项", "Showing {0} / {1}", visibleCount, ctrlBindRows.Count);
                ctrlVisibleLabel.ForeColor = visibleCount == 0 ? Theme.WarnText : Theme.InkMuted;
            }
            finally
            {
                ctrlScrollPanel.ContentHost.ResumeLayout(true);
                ctrlScrollPanel.ResumeLayout(true);
                NativeMethods.SetRedraw(ctrlScrollPanel, true);
                ctrlScrollPanel.Invalidate(true);
            }
        }

        Label BuildStackedCombo(Control parent, string title, int x, int y, int width, DarkComboBox combo, object[] choices)
        {
            Label lbl = LabelAt(parent, title, x, y, width, 18, Theme.InkSecondary);
            lbl.Font = fontSmall;
            ComboAt(parent, combo, x, y + 20, width, title, choices);
            return lbl;
        }

        void BuildStackedTextBox(Control parent, string title, int x, int y, int width, DarkTextBox box, string placeholderZh = "auto")
        {
            Label lbl = LabelAt(parent, title, x, y, width, 18, Theme.InkSecondary);
            lbl.Font = fontSmall;
            parent.Controls.Add(box);
            box.Font = Font;
            box.SetBounds(x, y + 20, width, 32);
            BindDarkTextBox(box, title, placeholderZh);
        }

        string GraphicsRisk(string key, string selected)
        {
            string value = selected == "default" ? NativePictureDefaults.Lookup(PictureBase(), key) : selected;
            if (key == "rt_local_shadows" && (value == "high" || value == "ultra"))
                return UiLang.T("上游 4K 测试中，光追局部阴影高或超高曾单独导致崩溃。建议中或低。", "RT local shadows at High or Ultra crashed a 4K test. Try Medium or Low.");
            if (value == "ultra" && (key == "local_shadow_quality" || key == "global_illumination_quality"))
                return UiLang.T("PS5 Pro 配合多项超高时，4K 测试曾崩溃。建议降至高。", "A PS5 Pro 4K test with several Ultra settings crashed. Try High.");
            if (IsHighTreeQualityRisk(key, value))
                return UiLang.T("树木品质高或超高可能出现整树显隐。建议中。", "High or Ultra trees may pop in. Try Medium.");
            return "";
        }

        void RefreshGraphicsRisk()
        {
            if (advancedAdvice == null) return;
            var warnings = new List<string>();
            foreach (var key in new[] { "rt_local_shadows", "local_shadow_quality", "global_illumination_quality", "tree_quality" })
            {
                string risk = GraphicsRisk(key, GetSettingValue(key));
                if (risk != "") warnings.Add(AllSettingDefs[key].Label + "  ·  " + risk);
            }
            if (optSunAtlas.Checked)
            {
                string sun = GetSettingValue("directional_shadow_quality");
                if (sun == "default") sun = NativePictureDefaults.Lookup(PictureBase(), "directional_shadow_quality");
                if (sun != "high") warnings.Add(UiLang.T("太阳阴影增强仅匹配原生高档图集。", "Sun shadow boost needs native High sun shadows."));
                if (detectedVramGb < 16 || HardwareInfo.DetectTotalRamGb() < 24)
                    warnings.Add(UiLang.T("太阳阴影增强需 16 GB 显存和 24 GB 内存。", "Sun shadow boost needs 16 GB VRAM and 24 GB RAM."));
            }
            string text = warnings.Count == 0 ? UiLang.T("以上开关下次启动生效 · 禁用光追保留品质值和场景结构", "Next launch · RT switches retain quality settings and scene structures.")
                : UiLang.Format("{0} 项风险 · {1}", "{0} at risk · {1}", warnings.Count, warnings[0]);
            advancedAdvice.ForeColor = warnings.Count == 0 ? Theme.InkMuted : Theme.WarnText;
            advancedAdvice.Text = text;
            hints.SetToolTip(advancedAdvice, warnings.Count > 0 ? string.Join(Environment.NewLine, warnings) : text);
        }

        string AdviceLabel(string key, string value)
        {
            SettingDef def = AllSettingDefs[key];
            if (value == "default") return DefaultLabel(def);
            var choice = def.Choices.FirstOrDefault(c => c.Value == value);
            return choice == null ? value : choice.Display;
        }

        bool AdviceChanges(string key, string target)
        {
            string current = GetSettingValue(key);
            if (current == target) return false;
            if (current != "default") return true;
            string inherited = key == "texture_detail" ? "full" : NativePictureDefaults.Lookup(PictureBase(), key);
            Dictionary<string,string> observed;
            if (observedDefaults.TryGetValue(PictureBase(), out observed) && observed.ContainsKey(key))
                inherited = observed[key];
            return inherited != target;
        }

        void ApplyGraphicsAdvice(GraphicsAdvice plan)
        {
            foreach (var pair in plan.Changes)
                if (!AllSettingDefs[pair.Key].Choices.Any(c => c.Value == pair.Value))
                    throw new InvalidOperationException(pair.Key + " = " + pair.Value);
            SavePresetSnapshot();
            lastPresetSnapshot.PictureKeys = new HashSet<string>(plan.Changes.Where(p => AdviceChanges(p.Key, p.Value)).Select(p => p.Key));
            bool previous = loading;
            loading = true;
            try
            {
                foreach (var pair in plan.Changes)
                {
                    if (!lastPresetSnapshot.PictureKeys.Contains(pair.Key)) continue;
                    SetSettingComboValue(pair.Key, pair.Value);
                    SetSettingDirty(pair.Key);
                    UpdateSettingRowAppearance(pair.Key);
                }
            }
            finally { loading = previous; }
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1]) ReflowPictureGroups();
            if (tabBuilt[2]) ApplyUntestedFilter();
            ShowStatus(UiLang.T("已应用画质建议，尚未保存。可在画面预设页撤销。", "Graphics changes pending. Undo from Picture Presets."), Theme.Accent);
        }

        string RenderEstimate(out long output, out long render)
        {
            string res = EffectiveResolution();
            string up = GetSettingValue("upscaler");
            string quality = GetSettingValue("upscaler_mode");
            int w,h,rw,rh,pct;
            double scale;
            bool exact = F10SettingsCatalog.TryComputeInternalRender(res, up, quality, out w, out h, out rw, out rh, out scale, out pct);
            if (!exact)
            {
                w = rw = mode.SelectedIndex == 1 ? 3840 : 1920;
                h = rh = mode.SelectedIndex == 1 ? 2160 : 1080;
            }
            output = (long)w*h;
            render = (long)rw*rh;
            if (!exact || !IsValidSettingValue(AllSettingDefs["resolution"], res))
                return UiLang.T("输出未知，按主机模式估算", "Unknown output · Console estimate");
            string text = UiLang.T("输出 ", "Output ") + w + "×" + h;
            if (GetSettingValue("resolution") == "default") text += UiLang.T("（自动）", " (Auto)");
            if (up != "off" && IsValidSettingValue(AllSettingDefs["upscaler"], up)
                && IsValidSettingValue(AllSettingDefs["upscaler_mode"], quality))
                text += UiLang.T("  ·  估算内渲染 ", "  ·  Est. render ") + rw + "×" + rh;
            return text;
        }

        void ShowQualityAdvisor()
        {
            var hw = hardware.Result;
            int recent = GraphicsAdvice.RecentBudget(Path.Combine(CinderRoot, "logs", "play.log"), hw.Gpu);
            long output, render;
            string res = RenderEstimate(out output, out render);
            bool generated = !new[] { "default", "off" }.Contains(GetSettingValue("frame_generation"));
            using (var dlg = ReviewDialog(UiLang.T("预算建议 · 画质细项", "VRAM advice · Graphics details"), 724, 540))
            {
                dlg.Name = "BudgetReview";
                var card = Card(dlg, 16, 16, 692, 454);
                var level = new DarkComboBox();
                var names = new List<object> { UiLang.T("自动推荐", "Automatic") };
                for (int i = 0; i <= 10; i++) names.Add(UiLang.Format("等级 {0}", "Level {0}", i));
                BuildStackedCombo(card, UiLang.T("画质等级", "Quality level"), 14, 10, 162, level, names.ToArray());
                var summary = LabelAt(card, "", 193, 6, 485, 22, Theme.InkPrimary);
                LabelAt(card, res, 193, 27, 485, 21, Theme.InkSecondary).Font = fontSmall;
                var memory = LabelAt(card, "", 193, 48, 485, 21, Theme.InkSecondary);
                memory.Font = fontSmall;
                var preview = new TextBox { Bounds = new Rectangle(14, 74, 664, 320), Multiline = true, ReadOnly = true,
                    ScrollBars = ScrollBars.Vertical, BorderStyle = BorderStyle.None, BackColor = Theme.BgField, ForeColor = Theme.InkPrimary, Font = Font };
                card.Controls.Add(preview);
                LabelAt(card, UiLang.T("按显存预算、线程和渲染负载估算。只改上方画质细项，保留底座、超分、帧生成和运行项。\n日志预算来自旧会话，可能过时。保存前可在画面预设页撤销。",
                    "Based on VRAM, threads and render load. Only the listed details change. Base, upscaling, FG and runtime stay.\nLogged budgets may be stale. Undo from Picture Presets before saving."), 14, 398, 664, 48, Theme.InkSecondary).Font = fontSmall;
                GraphicsAdvice plan = null;
                var apply = ButtonAt(dlg, UiLang.T("应用建议", "Apply changes"), 546, 486, 162, 36, ButtonTone.Primary, ButtonGlyph.None,
                    delegate { ApplyGraphicsAdvice(plan); dlg.Close(); }, false);
                dlg.CancelButton = ButtonAt(dlg, UiLang.T("取消", "Cancel"), 412, 486, 120, 36, ButtonTone.Secondary, ButtonGlyph.None, dlg.Close, false);
                level.SelectedIndexChanged += delegate
                {
                    plan = GraphicsAdvice.Build(hw.Vram, recent, hw.Threads, output, render, generated, optSunAtlas.Checked, level.SelectedIndex-1);
                    var rows = new List<string>();
                    foreach (var pair in plan.Changes)
                    {
                        var old = GetSettingValue(pair.Key);
                        if (!AdviceChanges(pair.Key, pair.Value)) continue;
                        var def = AllSettingDefs[pair.Key];
                        rows.Add("  " + def.Label + "     " + AdviceLabel(pair.Key, old) + "   →   " + AdviceLabel(pair.Key, pair.Value));
                    }
                    summary.Text = UiLang.Format("推荐等级 {0} / 10   ·   {1} 项变化", "Suggested level {0} / 10   ·   {1} changes", plan.Recommended, rows.Count);
                    memory.Text = plan.Budget == 0 ? UiLang.T("预算未知，使用保守估算", "Budget unavailable · Conservative estimate")
                        : (recent > 0 && recent == plan.Budget ? UiLang.T("日志最低预算", "Log minimum") : UiLang.T("显存容量", "VRAM capacity")) +
                            UiLang.Format(" {0} MiB   ·   预留后估算 {1} MiB", " {0} MiB   ·   After reserves {1} MiB", plan.Budget, plan.Available);
                    preview.Text = rows.Count == 0 ? UiLang.T("已匹配此等级", "Already matches") : string.Join(Environment.NewLine, rows);
                    preview.SelectionStart = 0;
                    apply.Enabled = rows.Count > 0;
                };
                level.SelectedIndex = -1;
                level.SelectedIndex = 0;
                ShowReview(dlg);
            }
        }

        Label advancedAdvice;

        void BuildUntestedPage(Panel page)
        {
            CardPanel bar = Card(page, 24, 12, 888, 150);

            bar.Controls.Add(untestedSearchBox);
            untestedSearchBox.Font = Font;
            untestedSearchBox.SetBounds(16, 11, 248, 32);
            CheckAt(bar, advancedExpert, "专家模式", 278, 12, 118);
            advancedExpert.CheckedChanged += delegate { ApplyUntestedFilter(); };
            BindTip(untestedSearch, "输入中文名称、说明或英文键名过滤，例如 shadow、water、rt");
            untestedSearch.TextChanged += delegate { ApplyUntestedFilter(); };

            CheckAt(bar, untestedModifiedOnly, "仅看已修改", 402, 12, 128);
            untestedModifiedOnly.CheckedChanged += delegate { ApplyUntestedFilter(); };

            ButtonAt(bar, "清除筛选", 542, 11, 92, 32, ButtonTone.Ghost, ButtonGlyph.None, () =>
            {
                untestedSearch.Text = "";
                untestedModifiedOnly.Checked = false;
                SelectUntestedCategory("全部");
            }, false);

            PlaceLabel(bar, untestedVisibleLabel, UiLang.Format("显示 {0} / {1} 项", "Showing {0} / {1}", 89, 89), 718, 11, 152, 32, Theme.InkMuted);
            untestedVisibleLabel.Font = fontSmall;
            untestedVisibleLabel.TextAlign = ContentAlignment.MiddleRight;

            int cx = 16;
            for (int i = 0; i < F10SettingsCatalog.UntestedCategories.Length; i++)
            {
                string cat = F10SettingsCatalog.UntestedCategories[i];
                int cw = cat == "全部" ? 64 : 114;
                var chip = new FilterChip
                {
                    Text = UiLang.Tr(cat),
                    ValueTag = cat,
                    Font = fontSmall,
                    Selected = cat == selectedUntestedCategory,
                    Bounds = new Rectangle(cx, 51, cw, 28)
                };
                chip.Click += delegate { SelectUntestedCategory(cat); };
                bar.Controls.Add(chip);
                untestedCatChips.Add(chip);
                cx += cw + 8;
            }

            CheckAt(bar, optGpuPools, "GPU 池自适应", 16, 84, 171);
            BindTip(optGpuPools, "启动时根据主机底座、分辨率和画质调整游戏 GPU 内存池。实验功能，不能增加物理显存。", "Adjusts game GPU pools at launch for the selected base, resolution and quality. Experimental. Does not increase VRAM.");
            optGpuPools.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("gpu_pools"); MarkUnsaved(); RefreshDefaultLabels(); } };
            CheckAt(bar, optRtReflections, "禁用光追反射", 189, 84, 171);
            BindTip(optRtReflections, "只关闭光追反射。关掉此开关则由游戏决定反射路径。", "Disables ray-traced reflections. Leave unchecked for the game setting.");
            optRtReflections.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("rt_reflections"); MarkUnsaved(); RefreshDefaultLabels(); } };
            CheckAt(bar, optRtLighting, "禁用光追照明", 362, 84, 171);
            BindTip(optRtLighting, "关闭光追光照，保留原画质项。解除禁用后恢复游戏设置。", "Disables ray-traced lighting without erasing quality choices.");
            optRtLighting.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("rt_lighting"); MarkUnsaved(); RefreshDefaultLabels(); } };
            CheckAt(bar, optRtShadows, "禁用光追阴影", 535, 84, 171);
            BindTip(optRtShadows, "同时停用太阳、局部和远景灯光的光追阴影。普通阴影仍由画质项控制。", "Disables ray-traced shadows. Rasterized shadow quality remains separate.");
            optRtShadows.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("rt_shadows"); MarkUnsaved(); RefreshDefaultLabels(); } };
            CheckAt(bar, optSunAtlas, "太阳阴影增强", 708, 84, 171);
            BindTip(optSunAtlas, "仅扩大高档主太阳阴影图集。保留次级图集原始尺寸，降低 AMD 近处草影消失的风险。需 16 GB 显存和 24 GB 内存，重启后生效。", "Enlarges only the primary High sun atlas to avoid missing nearby grass shadows on AMD. Requires 16 GB VRAM, 24 GB RAM and a restart.");
            optSunAtlas.CheckedChanged += delegate { if (!loading) { dirtyOptionKeys.Add("sun_atlas"); MarkUnsaved(); RefreshDefaultLabels(); } };
            advancedAdvice = LabelAt(bar, "", 16, 115, 699, 27, Theme.InkMuted);
            advancedAdvice.Font = fontSmall;
            ButtonAt(bar, "预算建议", 724, 114, 146, 28, ButtonTone.Secondary, ButtonGlyph.None,
                () => RunAction(ShowQualityAdvisor), false);
            CardPanel listCard = Card(page, 24, 172, 888, 416);

            var hdr = new DoubleBufferedPanel
            {
                BackColor = Theme.BgSurfaceAlt,
                Bounds = new Rectangle(1, 1, 886, 34),
                TabStop = false
            };
            hdr.Paint += delegate(object sender, PaintEventArgs e)
            {
                using (var pen = new Pen(Theme.BorderSubtle, 1f))
                    e.Graphics.DrawLine(pen, 0, hdr.Height - 1, hdr.Width, hdr.Height - 1);
            };
            listCard.Controls.Add(hdr);

            Label c1 = LabelAt(hdr, "分类", 16, 0, 96, 33, Theme.InkMuted);
            c1.Font = fontMicro;
            Label c2 = LabelAt(hdr, "设置项与键名", 120, 0, 310, 33, Theme.InkMuted);
            c2.Font = fontMicro;
            Label c3 = LabelAt(hdr, "生效方式", 440, 0, 74, 33, Theme.InkMuted);
            c3.Font = fontMicro;
            c3.TextAlign = ContentAlignment.MiddleCenter;
            advancedValueHeader = LabelAt(hdr, "当前值", 528, 0, 330, 33, Theme.InkMuted);
            advancedValueHeader.Font = fontMicro;
            RefreshDefaultLabels();

            untestedListView = new UntestedListView(GetSettingValue, OnUntestedValueChanged, hints, DefaultLabel);
            untestedListView.Risk = GraphicsRisk;
            untestedListView.Font = Font;
            untestedListView.Bounds = new Rectangle(1, 35, 886, 380);
            listCard.Controls.Add(untestedListView);
        }

        static bool IsHighTreeQualityRisk(string key, string value)
        {
            if (!string.Equals(key, "tree_quality", StringComparison.OrdinalIgnoreCase)) return false;
            return string.Equals(value, "high", StringComparison.OrdinalIgnoreCase)
                || string.Equals(value, "ultra", StringComparison.OrdinalIgnoreCase);
        }

        void OnUntestedValueChanged(string key, string value)
        {
            string normalized = string.IsNullOrEmpty(value) ? "default" : value;
            settingsValues[key] = normalized;
            SetSettingDirty(key);
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateLivePipelinePreview();
            if (untestedModifiedOnly.Checked) ApplyUntestedFilter(true);
            else if (untestedListView != null) untestedListView.Invalidate();
            if (IsHighTreeQualityRisk(key, normalized))
            {
                ShowStatus(UiLang.Format(
                    "注意：高档树木品质的行车对照中观察到整树显隐。当前为 {0}，日常建议保持默认。",
                    "Whole-tree pop-in was observed in driving comparisons at higher Tree Quality. Current value: {0}. Stock is recommended for daily play.",
                    normalized), Theme.WarnText);
            }
        }

        void SelectUntestedCategory(string category)
        {
            selectedUntestedCategory = category;
            for (int i = 0; i < untestedCatChips.Count; i++)
                untestedCatChips[i].Selected = untestedCatChips[i].ValueTag == category;
            ApplyUntestedFilter();
        }

        static void ApplyWhenBadgeStyle(PillBadge badge, string whenNote)
        {
            badge.Text = UiLang.Tr(whenNote);
            if (whenNote == "下次启动")
            {
                badge.PillBackColor = Theme.WarnBg;
                badge.PillForeColor = Theme.WarnText;
                badge.PillBorderColor = Theme.WarnBorder;
            }
            else if (whenNote == "立即(重置)")
            {
                badge.PillBackColor = Theme.InfoBg;
                badge.PillForeColor = Theme.InfoText;
                badge.PillBorderColor = Color.FromArgb(46, 78, 118);
            }
            else
            {
                badge.PillBackColor = Theme.BgField;
                badge.PillForeColor = Theme.InkMuted;
                badge.PillBorderColor = Theme.BorderSubtle;
            }
        }

        static readonly HashSet<string> CommonAdvancedKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase)
        {
            "global_illumination_quality", "reflection_quality", "bvh_quality", "rt_local_shadows", "rt_dynamic_shadows",
            "directional_shadow_quality", "local_shadow_quality", "shadow_soft_shadows", "texture_streaming_quality",
            "object_detail_distance", "grass_lod", "imposter_quality", "volumetrics_quality", "water_quality",
            "tree_quality", "vehicle_lod_bias", "vrs_enabled", "map_msaa",
            "ambient_lighting_quality", "terrain_quality", "hair_quality", "rt_directional_shadows",
            "rt_lod_light_shadows", "ssro_sample_count", "volumetrics_raymarch_resolution_unclamped"
        };

        void ApplyUntestedFilter(bool keepPosition = false)
        {
            if (untestedListView == null) return;
            string query = (untestedSearch.Text ?? "").Trim();
            string category = selectedUntestedCategory ?? "全部";
            bool modifiedOnly = untestedModifiedOnly.Checked;

            var visible = new List<SettingDef>(F10SettingsCatalog.UntestedSettings.Length);
            for (int i = 0; i < F10SettingsCatalog.UntestedSettings.Length; i++)
            {
                SettingDef def = F10SettingsCatalog.UntestedSettings[i];
                if (!advancedExpert.Checked && !modifiedOnly && query.Length == 0 && !CommonAdvancedKeys.Contains(def.Key)) continue;
                if (category != "全部" && def.Category != category) continue;
                if (query.Length > 0)
                {
                    bool inLabel = def.Label.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0
                        || def.LabelZh.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0;
                    bool inKey = def.Key.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0;
                    bool inDesc = def.Description.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0
                        || def.DescriptionZh.IndexOf(query, StringComparison.OrdinalIgnoreCase) >= 0;
                    if (!inLabel && !inKey && !inDesc) continue;
                }
                if (modifiedOnly && !IsSettingModified(def.Key)) continue;
                visible.Add(def);
            }

            untestedListView.SetRows(visible, keepPosition);
            untestedVisibleLabel.Text = UiLang.Format("显示 {0} / {1} 项", "Showing {0} / {1}", visible.Count, F10SettingsCatalog.UntestedSettings.Length);
            untestedVisibleLabel.ForeColor = visible.Count == 0 ? Theme.WarnText : Theme.InkMuted;
        }

        // Keep generic FG independent for other backends and while switched off.
        // 5x is valid for MVFG but maps to stock 2x on the Intel path.
        void SyncXeRate(bool fromXe)
        {
            if (GetSettingValue("frame_generator") != "xess") return;
            string rate = GetSettingValue("frame_generation");
            if (rate == "off" || rate == "default") return;
            if (fromXe)
            {
                if (xefgMult.SelectedIndex < 0) return;
                SetSettingComboValue("frame_generation", XefgMultValues[xefgMult.SelectedIndex] + "x");
                SetSettingDirty("frame_generation");
                UpdateSettingRowAppearance("frame_generation");
                return;
            }
            int index = Array.FindIndex(XefgMultValues, value => value + "x" == rate);
            index = Math.Max(index, 0);
            if (xefgMult.SelectedIndex == index) return;
            bool previous = loading;
            loading = true;
            try
            {
                xefgMult.SelectedIndex = index;
                xefgUnlock.Checked = false;
                dirtyOptionKeys.Add("xefg_mult");
                dirtyOptionKeys.Add("xefg_unlock");
            }
            finally { loading = previous; }
        }

        void ApplyXeFgControlState()
        {
            bool higher = xefgMult.SelectedIndex > 0;
            xefgUnlock.Enabled = higher;
            string tip = higher
                ? UiLang.T("仅对 3×、4× 或 6× 生效。勾选后会修改 XeSS-FG DLL 内存，可能导致崩溃。", "Applies only to 3x, 4x or 6x. It modifies XeSS-FG DLL memory and may crash the game.")
                : UiLang.T("2× 不需要内存补丁。请先选择 3×、4× 或 6×，再启用此选项。", "2x does not need a memory patch. Select 3x, 4x or 6x before enabling this option.");
            hints.SetToolTip(xefgUnlock, tip);
            if (!higher) xefgUnlock.Checked = false;
        }

        void LoadAllSettings()
        {
            observedDefaults.Clear();
            LoadSettingsFrom(ReadSettingsIni(EnsureSettingsIniPath()));
        }

        void LoadSettingsFrom(Dictionary<string, string> f10Values)
        {
            bool prevLoading = loading;
            loading = true;
            try
            {
                DiscardPresetSnapshot();
                dirtySettingKeys.Clear();
                dirtyOptionKeys.Clear();
                var opt = ReadIniFlat(OptionsPath);
                keepNativeTaa = GetVal(opt, "upscaler_keep_taa", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                string detectedGame = TryValidFolder(GetRememberedValue("game"), LauncherDirectory)
                    ?? TryValidFolder(ReadConfiguredGameFolder(), CinderRoot)
                    ?? AutoDetectGameFolder();
                game.Text = detectedGame ?? (!string.IsNullOrEmpty(GetRememberedValue("game")) ? GetRememberedValue("game") : ReadConfiguredGameFolder());
                string savedMode = GetRememberedValue("mode");
                mode.SelectedIndex = string.IsNullOrEmpty(savedMode) ? (detectedVramGb >= 12 ? 1 : 0) : (savedMode == "x" ? 1 : 0);
                intro.Checked = GetRememberedValue("intro") == "true";

                budget.Text = GetVal(opt, "stream_budget", "default");
                cardBudget.Text = GetVal(opt, "card_budget", "default");
                input.SelectedIndex = Math.Max(0, Array.IndexOf(InputValues, GetVal(opt, "input", "auto").ToLowerInvariant()));
                prompts.SelectedIndex = Math.Max(0, Array.IndexOf(PromptValues, GetVal(opt, "prompts", "auto").ToLowerInvariant()));
                string thr = GetVal(opt, "preload_threads", "default");
                if (thr.Equals("default", StringComparison.OrdinalIgnoreCase))
                {
                    threads.SelectedIndex = 0;
                }
                else
                {
                    threads.SelectedItem = thr;
                    if (threads.SelectedIndex < 0) threads.SelectedIndex = 0;
                }
                gpuQueue.SelectedIndex = Math.Max(0, Array.IndexOf(QueueValues, GetVal(opt, "gpu_queue", "single").ToLowerInvariant()));
                cpuPriority.SelectedIndex = Math.Max(0, Array.IndexOf(CpuPriorityValues, GetVal(opt, "cpu_priority", "abovenormal").ToLowerInvariant()));
                displayMode.SelectedIndex = Math.Max(0, Array.IndexOf(DisplayModeValues, GetVal(opt, "display_mode", "borderless").ToLowerInvariant()));
                LoadOptionCombo(fsrFgVersion, 2, opt, "fsr_fg_version", "default");
                fsrProxy.Checked = GetVal(opt, "fsr_proxy", "off").Trim().Equals("on", StringComparison.OrdinalIgnoreCase);
                lowRamGuard.Checked = GetVal(opt, "low_ram_guard", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                string rawPacing;
                if (opt.TryGetValue("frame_pacing", out rawPacing) && !string.IsNullOrEmpty(rawPacing))
                {
                    int fpIdx = Array.IndexOf(FramePacingValues, rawPacing.Trim().ToLowerInvariant());
                    framePacing.SelectedIndex = fpIdx >= 0 ? fpIdx : 0;
                }
                else
                {
                    framePacing.SelectedIndex = GetVal(opt, "even_pacing", "on").Equals("off", StringComparison.OrdinalIgnoreCase) ? 2 : 0;
                }
                int sbIdx = Array.IndexOf(SwapchainBufferValues, GetVal(opt, "swapchain_buffers", "3").Trim());
                swapchainBuffers.SelectedIndex = sbIdx >= 0 ? sbIdx : 0;
                int xfmIdx = Array.IndexOf(XefgMultValues, GetVal(opt, "xefg_mult", "2").Trim());
                xefgMult.SelectedIndex = xfmIdx >= 0 ? xfmIdx : 0;
                xefgUnlock.Checked = xfmIdx > 0 && GetVal(opt, "xefg_unlock", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                xefgPacing.Checked = GetVal(opt, "xefg_pacing", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                ApplyXeFgControlState();
                string af = GetVal(opt, "anisotropy", "default").ToLowerInvariant();
                if (Array.IndexOf(AnisotropyValues, af + "x") >= 0) af += "x";
                anisotropy.SelectedIndex = Math.Max(0, Array.IndexOf(AnisotropyValues, af));
                int fvIdx = Array.IndexOf(FsrVersionValues, GetVal(opt, "fsr_version", "auto").Trim().ToLowerInvariant());
                fsrVersion.SelectedIndex = fvIdx >= 0 ? fvIdx : 0;
                int rtspIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "rt_stage_post_build", "auto").Trim().ToLowerInvariant());
                rtStagePostBuild.SelectedIndex = rtspIdx >= 0 ? rtspIdx : 0;
                placedUnmapEvict.Checked = !GetVal(opt, "placed_unmap_evict", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                recordPool.Checked = !GetVal(opt, "record_pool", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                d16DepthBias.Checked = !GetVal(opt, "d16_depth_bias", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                mvfgInterface.Checked = GetVal(opt, "mvfg_interface", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                int dcwIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "driver_cache_warm", "auto").Trim().ToLowerInvariant());
                driverCacheWarm.SelectedIndex = dcwIdx >= 0 ? dcwIdx : 0;
                crashDump.Checked = !GetVal(opt, "crash_dump", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                physicalKeys.Checked = GetVal(opt, "physical_keys", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                pauseMenu.Checked = GetVal(opt, "pause_menu", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(largePages, LargePagesChoices.Length, opt, "large_pages", "off");
                d3d12Dred.Checked = GetVal(opt, "d3d12_dred", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(packCopies, 3, opt, "pack_copies", "off");
                ownedSlab.Checked = !GetVal(opt, "owned_slab", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                sessionWatch.Checked = GetVal(opt, "session_watch", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                residencyAliasPool.Checked = GetVal(opt, "residency_alias_pool", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                LoadPipelineGuard(opt, false);
                audioLock.Checked = !GetVal(opt, "audio_lock", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(waitSpin, 3, opt, "wait_spin_us", "50", " µs");
                LoadOptionCombo(dstorageStaging, 3, opt, "dstorage_staging_mb", "128", " MiB");
                LoadOptionCombo(keptMips, KeptMipsChoices.Length, opt, "kept_mips_mb", "default", " MiB");
                hidePipelineBanner.Checked = GetVal(opt, "hide_pipeline_banner", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                int rpIdx = Array.IndexOf(RecordPriorityLevelValues, GetVal(opt, "record_priority_level", "2").ToLowerInvariant());
                recordPriorityLevel.SelectedIndex = rpIdx >= 0 ? rpIdx : 0;
                int cebIdx = Array.IndexOf(CopyEnhancedBarrierValues, GetVal(opt, "copy_enhanced_barrier", "auto").ToLowerInvariant());
                copyEnhancedBarrier.SelectedIndex = cebIdx >= 0 ? cebIdx : 0;
                int ffpIdx = Array.IndexOf(AmdFastFpValues, GetVal(opt, "amd_fast_fp", "auto").ToLowerInvariant());
                amdFastFp.SelectedIndex = ffpIdx >= 0 ? ffpIdx : 0;
                int fp16Idx = Array.IndexOf(NativeFp16Values, GetVal(opt, "native_fp16", "auto").ToLowerInvariant());
                nativeFp16.SelectedIndex = fp16Idx >= 0 ? fp16Idx : 0;
                int rhhIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "retire_hold_heaps", "auto").ToLowerInvariant());
                retireHoldHeaps.SelectedIndex = rhhIdx >= 0 ? rhhIdx : 0;
                int dspIdx = Array.IndexOf(DstoragePriorityValues, GetVal(opt, "dstorage_priority", "auto").ToLowerInvariant());
                dstoragePriority.SelectedIndex = dspIdx >= 0 ? dspIdx : 0;
                subrenderTlsCache.Checked = !GetVal(opt, "subrender_tls_cache", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                rtUpdateCache.Checked = !GetVal(opt, "rt_update_cache", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                stagingGpuUpload.Checked = !GetVal(opt, "staging_gpu_upload", "off").Equals("off", StringComparison.OrdinalIgnoreCase);
                subrenderOrder.Checked = !GetVal(opt, "subrender_order", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                asyncGamesave.Checked = !GetVal(opt, "async_gamesave", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                warmCompute.Checked = !GetVal(opt, "warm_compute", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                giReflectFix.Checked = !GetVal(opt, "gi_reflect_fix", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                amdPlainBranches.Checked = !GetVal(opt, "amd_plain_branches", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                SetComboByValue(dualsenseBluetooth, GetVal(opt, "dualsense_bluetooth", "off"));
                int dstIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "dualsense_triggers", "auto").ToLowerInvariant());
                dualsenseTriggers.SelectedIndex = dstIdx >= 0 ? dstIdx : 0;
                int dstsIdx = Array.IndexOf(DualSenseTriggerStyleValues, GetVal(opt, "dualsense_trigger_style", "auto").ToLowerInvariant());
                dualsenseTriggerStyle.SelectedIndex = dstsIdx >= 0 ? dstsIdx : 0;
                int dshIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "dualsense_haptics", "auto").ToLowerInvariant());
                dualsenseHaptics.SelectedIndex = dshIdx >= 0 ? dshIdx : 0;
                int dssIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "dualsense_speaker", "auto").ToLowerInvariant());
                dualsenseSpeaker.SelectedIndex = dssIdx >= 0 ? dssIdx : 0;
                int dssdbIdx = Array.IndexOf(DualSenseSpeakerDbValues, GetVal(opt, "dualsense_speaker_db", "auto").ToLowerInvariant());
                dualsenseSpeakerDb.SelectedIndex = dssdbIdx >= 0 ? dssdbIdx : 0;
                int dsprIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "dualsense_police_radio", "auto").ToLowerInvariant());
                dualsensePoliceRadio.SelectedIndex = dsprIdx >= 0 ? dsprIdx : 0;
                int dslpIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "dualsense_lowpass", "auto").ToLowerInvariant());
                dualsenseLowpass.SelectedIndex = dslpIdx >= 0 ? dslpIdx : 0;
                int dsslIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "dualsense_speed_limiter", "auto").ToLowerInvariant());
                dualsenseSpeedLimiter.SelectedIndex = dsslIdx >= 0 ? dsslIdx : 0;
                int dsl2Idx = Array.IndexOf(DualSenseSideIntensityValues, GetVal(opt, "dualsense_trigger_l2", "same").ToLowerInvariant());
                dualsenseTriggerL2.SelectedIndex = dsl2Idx >= 0 ? dsl2Idx : 0;
                int dsr2Idx = Array.IndexOf(DualSenseSideIntensityValues, GetVal(opt, "dualsense_trigger_r2", "same").ToLowerInvariant());
                dualsenseTriggerR2.SelectedIndex = dsr2Idx >= 0 ? dsr2Idx : 0;
                treeTrace.Checked = GetVal(opt, "tree_trace", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                treeHandoff.Checked = GetVal(opt, "tree_handoff", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                gpuProgress.Checked = GetVal(opt, "gpu_progress", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                streamTrace.Checked = GetVal(opt, "stream_trace", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                int pgIdx = Array.IndexOf(AutoOnOffValues, GetVal(opt, "precompile_guard", "auto").ToLowerInvariant());
                precompileGuard.SelectedIndex = pgIdx >= 0 ? pgIdx : 0;
                LoadOptionCombo(treeLodScale, 10, opt, "tree_lod_scale", "1");
                string margin;
                treeRequestMargin.Text = opt.TryGetValue("tree_request_margin", out margin) ? margin : "auto";
                LoadOptionCombo(dstorageBudget, 3, opt, "dstorage_budget", "auto");
                LoadOptionCombo(stagingPoolMb, 3, opt, "staging_pool_mb", "auto");
                LoadOptionCombo(stagingThresholdMb, 3, opt, "staging_threshold_mb", "auto");
                LoadOptionCombo(consolePreset, ConsolePresetChoices.Length, opt, "console_preset", "default");
                rainFix.Checked = !GetVal(opt, "rain_fix", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                giDowngradeFix.Checked = !GetVal(opt, "gi_downgrade_fix", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                waterDisturberOrder.Checked = !GetVal(opt, "water_disturber_order", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                heatHaze.Checked = !GetVal(opt, "heat_haze", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(optOcclusion, AutoOnOffChoices.Length, opt, "opt_occlusion", "auto");
                soundThreads.Checked = !GetVal(opt, "sound_threads", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(mipBias, MipBiasChoices.Length, opt, "mip_bias", "auto-soft");
                string customFsr;
                foreach (string key in RuntimeKeys)
                    runtimeValues[key] = GetVal(opt,key,RuntimeDefault(key)).Trim().ToLowerInvariant();
                fsrCustomPath.Text = opt.TryGetValue("fsr_custom_path", out customFsr) ? customFsr.Trim() : "";
                LoadOptionCombo(dlssPreset, DlssPresetChoices.Length, opt, "dlss_preset", "auto");
                LoadOptionCombo(dlssBiasMask, DlssBiasMaskChoices.Length, opt, "dlss_bias_mask", "auto");
                LoadOptionCombo(fgCameraMode, FgCameraModeChoices.Length, opt, "fg_camera_mode", "real");
                LoadOptionCombo(mfgUnlocker, AutoOnOffChoices.Length, opt, "mfg_unlocker", "auto");
                LoadOptionCombo(fgBackend, FgBackendChoices.Length, opt, "fg_backend", "auto");
                neuralRendering.Checked = GetVal(opt, "neural_rendering", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(nrScale, NrScaleChoices.Length, opt, "nr_scale", "1.0");
                LoadOptionCombo(nrReuse, NrReuseChoices.Length, opt, "nr_reuse", "0");
                pagerDecommit.Checked = !GetVal(opt, "pager_decommit", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                texKeepHot.Checked = !GetVal(opt, "tex_keep_hot", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(vramReserve, VramReserveChoices.Length, opt, "vram_reserve", "auto");
                LoadOptionCombo(cleanShadows, CleanShadowsChoices.Length, opt, "clean_shadows", "auto");
                LoadOptionCombo(frameLatency, FrameLatencyChoices.Length, opt, "frame_latency", "default");
                earlyDepthRecover.Checked = !GetVal(opt, "early_depth_recover", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                waveUniformOpt.Checked = !GetVal(opt, "wave_uniform_opt", "on").Equals("off", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(titlePriorityMax, TitlePriorityMaxChoices.Length, opt, "title_priority_max", "off");
                remapReadBackoff.Checked = GetVal(opt, "remap_read_backoff", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                xmemRejectSmall2m.Checked = GetVal(opt, "xmem_reject_small_2m", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(rdna3WireNoConservative, Rdna3WireNoConservativeChoices.Length, opt, "rdna3_wire_no_conservative", "off");
                LoadOptionCombo(rdna3LodCrossfade, Rdna3LodCrossfadeChoices.Length, opt, "rdna3_lod_crossfade", "off");
                LoadOptionCombo(texBlockMb, TexBlockMbChoices.Length, opt, "tex_block_mb", "default");
                sparseRetain.Checked = GetVal(opt, "sparse_retain", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                asyncLog.Checked = GetVal(opt, "async_log", "on").Equals("on", StringComparison.OrdinalIgnoreCase);
                optGpuPools.Checked = GetVal(opt, "gpu_pools", "off").Equals("auto", StringComparison.OrdinalIgnoreCase);
                optRtReflections.Checked = GetVal(opt, "rt_reflections", "default").Equals("off", StringComparison.OrdinalIgnoreCase);
                optRtLighting.Checked = GetVal(opt, "rt_lighting", "default").Equals("off", StringComparison.OrdinalIgnoreCase);
                optRtShadows.Checked = GetVal(opt, "rt_shadows", "default").Equals("off", StringComparison.OrdinalIgnoreCase);
                optSunAtlas.Checked = GetVal(opt, "sun_atlas", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                cableAa.Checked = GetVal(opt, "cable_aa", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                keyPedals.Checked = GetVal(opt, "key_pedals", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                padAwake.Checked = GetVal(opt, "pad_awake", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                retailGuards.Checked = GetVal(opt, "retail_guards", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                noMods.Checked = GetVal(opt, "no_mods", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                padDisconnect.SelectedIndex = DisconnectIndex(opt);
                rtCompactPrebuilt.Checked = GetVal(opt, "rt_compact_prebuilt", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                LoadOptionCombo(aliasTiledAmd, AliasTiledAmdChoices.Length, opt, "alias_tiled_amd", "off");
                LoadOptionCombo(aliasOverlapLimit, AliasOverlapLimitChoices.Length, opt, "alias_overlap_limit", "default");
                loadedOptionValues = ReadOptionControls();
                minimizeOnLaunch.Checked = GetRememberedValue("minimize_on_launch") != "false";
                SyncLowRuntime();
                SetLowSpecMode(GetRememberedValue("low_spec_mode"));
                hardwareAutoAdapt.Checked = GetRememberedValue("hardware_auto_adapt") != "false";
                preload.Checked = false;

                string optRate = GetVal(opt, "frame_rate", "default");
                string iniRate = GetVal(f10Values, "frame_rate", "default");
                string normalizedOptRate = optRate.ToLowerInvariant();
                string effectiveRate = normalizedOptRate != "default" && IsValidOptionValue("frame_rate", normalizedOptRate) ? normalizedOptRate : iniRate;
                f10Values["frame_rate"] = effectiveRate;

                string optHdr = GetVal(opt, "hdr", "off");
                string iniHdr = GetVal(f10Values, "hdr", "default");
                bool migrateOptHdr = optHdr.Equals("on", StringComparison.OrdinalIgnoreCase);
                string effectiveHdr = migrateOptHdr ? "on" : iniHdr;
                f10Values["hdr"] = effectiveHdr;
                hdrOutput.Checked = effectiveHdr.Equals("on", StringComparison.OrdinalIgnoreCase);

                automaticResolution = ChooseDisplayResolution(HardwareInfo.PrimaryDisplayPixels());
                settingsValues.Clear();
                foreach (SettingDef def in PersistedSettings)
                {
                    string val = GetVal(f10Values, def.Key, "default");
                    if (def.Key == "resolution") val = ReadResolutionChoice(val);
                    settingsValues[def.Key] = val;
                    SetSettingComboValue(def.Key, val);
                    UpdateSettingRowAppearance(def.Key);
                }
                SetComboByValue(rateRun, effectiveRate);

                LoadControls();
                ClearUnsaved();
                bool hwAdaptedOnStartup = false;
                if (!startupHardwareChecked)
                {
                    startupHardwareChecked = true;
                    hwAdaptedOnStartup = EvaluateHardwareAutoAdapt(CurrentHardwareProfile(), opt, true);
                }
                UpdateModifiedCounters();
                UpdateSummaryBadges();
                UpdateGameDirBadge();
                UpdateLivePipelinePreview();
                if (tabBuilt[1]) ReflowPictureGroups();
                if (tabBuilt[2]) ApplyUntestedFilter();
                if (tabBuilt[3]) ApplyControlsFilter();
                UpdateButtons();

                if (!RuntimeExists()) ShowStatus(UiLang.Tr("找不到内置运行文件（请确认 .\\Cinder\\bin\\cinder.exe 存在）。"), Theme.WarnText);
                else if (hwAdaptedOnStartup && !string.IsNullOrEmpty(hardwareAdaptNotice)) ShowStatus(hardwareAdaptNotice, Theme.Accent);
                else ShowStatus(UiLang.Tr("已就绪，当前设置已载入"), Theme.Accent);
            }
            finally { loading = prevLoading; }
        }

        void LoadControls()
        {
            var ctrl = ReadIniFlat(ControlsPath);
            string profile = GetVal(ctrl, "profile", "").ToLowerInvariant();
            if (profile != "modern" && profile != "classic" && profile != "custom")
            {
                bool hasAnyBind = F10SettingsCatalog.ControlBindings.Any(b => ctrl.ContainsKey(b.Key));
                profile = hasAnyBind ? "custom" : "modern";
            }

            string sensRaw = GetVal(ctrl, "sensitivity", "1.0");
            string sensVal = "1.0";
            double sensNum;
            if (double.TryParse(sensRaw, NumberStyles.Float, CultureInfo.InvariantCulture, out sensNum))
            {
                SettingChoice best = F10SettingsCatalog.SensitivityChoices
                    .OrderBy(c => Math.Abs(double.Parse(c.Value, CultureInfo.InvariantCulture) - sensNum))
                    .First();
                sensVal = best.Value;
            }

            string adsRaw = GetVal(ctrl, "ads_sensitivity", "1.0");
            string adsVal = "1.0";
            double adsNum;
            if (double.TryParse(adsRaw, NumberStyles.Float, CultureInfo.InvariantCulture, out adsNum))
            {
                SettingChoice bestAds = F10SettingsCatalog.AdsSensitivityChoices
                    .OrderBy(c => Math.Abs(double.Parse(c.Value, CultureInfo.InvariantCulture) - adsNum))
                    .First();
                adsVal = bestAds.Value;
            }

            string autoCenter = GetVal(ctrl, "vehicle_auto_center", "1").ToLowerInvariant();
            if (autoCenter != "0" && autoCenter != "1" && autoCenter != "auto") autoCenter = "1";

            controlValues.Clear();
            controlValues["profile"] = profile;
            controlValues["sensitivity"] = sensVal;
            controlValues["invert_y"] = NormalizeBinary(GetVal(ctrl, "invert_y", "0"));
            controlValues["wheel_invert"] = NormalizeBinary(GetVal(ctrl, "wheel_invert", "0"));
            controlValues["vehicle_auto_center"] = autoCenter;
            controlValues["keyboard_driving"] = NormalizeBinary(GetVal(ctrl, "keyboard_driving", profile == "classic" ? "1" : "0"));
            controlValues["ads_sensitivity"] = adsVal;
            controlValues["lmb_melee"] = NormalizeBinary(GetVal(ctrl, "lmb_melee", "0"));
            controlValues["flight_mouse"] = NormalizeBinary(GetVal(ctrl, "flight_mouse", "0"));

            foreach (ControlBindDef def in F10SettingsCatalog.ControlBindings)
            {
                string fallback = profile == "classic" ? def.ClassicDefault : def.ModernDefault;
                controlValues[def.Key] = GetVal(ctrl, def.Key, fallback);
            }
            if (tabBuilt[3]) SyncControlWidgetsFromState();
            controlsDirty = false;
            UpdateControlsFileStatusLabel();
        }

        void SyncControlWidgetsFromState()
        {
            SetComboByValue(ctrlProfile, GetVal(controlValues, "profile", "modern"));
            SetComboByValue(ctrlSensitivity, GetVal(controlValues, "sensitivity", "1.0"));
            SetComboByValue(ctrlInvertY, GetVal(controlValues, "invert_y", "0"));
            SetComboByValue(ctrlWheelInvert, GetVal(controlValues, "wheel_invert", "0"));
            SetComboByValue(ctrlAutoCenter, GetVal(controlValues, "vehicle_auto_center", "1"));
            SetComboByValue(ctrlKeyboardDriving, GetVal(controlValues, "keyboard_driving", "0"));
            SetComboByValue(ctrlAdsSensitivity, GetVal(controlValues, "ads_sensitivity", "1.0"));
            SetComboByValue(ctrlLmbMelee, GetVal(controlValues, "lmb_melee", "0"));
            SetComboByValue(ctrlFlightMouse, GetVal(controlValues, "flight_mouse", "0"));
            foreach (ControlBindDef def in F10SettingsCatalog.ControlBindings)
            {
                TextBox box;
                if (ctrlBindBoxes.TryGetValue(def.Key, out box))
                    box.Text = TranslateBinding(GetVal(controlValues, def.Key, def.ModernDefault), false);
            }
        }

        void ApplyControlPreset(string profile)
        {
            bool prevLoading = loading;
            loading = true;
            try
            {
                controlValues["profile"] = profile;
                string kd = profile == "classic" ? "1" : "0";
                controlValues["keyboard_driving"] = kd;
                if (tabBuilt[3]) SetComboByValue(ctrlKeyboardDriving, kd);
                foreach (ControlBindDef def in F10SettingsCatalog.ControlBindings)
                {
                    string val = profile == "classic" ? def.ClassicDefault : def.ModernDefault;
                    controlValues[def.Key] = val;
                    TextBox box;
                    if (ctrlBindBoxes.TryGetValue(def.Key, out box)) box.Text = TranslateBinding(val, false);
                }
            }
            finally { loading = prevLoading; }
        }

        void ResetPictureDefaults()
        {
            bool prevLoading = loading;
            loading = true;
            try
            {
                foreach (SettingDef def in F10SettingsCatalog.PictureSettings)
                {
                    SetSettingComboValue(def.Key, "default");
                    SetSettingDirty(def.Key);
                    UpdateSettingRowAppearance(def.Key);
                }
                hdrOutput.Checked = false;
            }
            finally { loading = prevLoading; }
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1] && pictureModifiedOnly != null && pictureModifiedOnly.Checked) ReflowPictureGroups();
            ShowStatus(UiLang.Tr("已将「F10 · 画面预设」重置为默认值（需点击保存或启动后写入文件）。"), Theme.Accent);
        }

        void ResetUntestedDefaults()
        {
            optGpuPools.Checked = optRtReflections.Checked = optRtLighting.Checked = optRtShadows.Checked = optSunAtlas.Checked = false;
            for (int i = 0; i < F10SettingsCatalog.UntestedSettings.Length; i++)
            {
                string key = F10SettingsCatalog.UntestedSettings[i].Key;
                settingsValues[key] = "default";
                SetSettingDirty(key);
            }
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[2]) ApplyUntestedFilter();
            ShowStatus(UiLang.Tr("已将「F10 · 进阶画质」全部重置为官方默认（需点击保存或启动后写入文件）。"), Theme.Accent);
        }

        void ResetControlsDefaults()
        {
            bool prevLoading = loading;
            loading = true;
            try
            {
                controlValues["profile"] = "modern";
                controlValues["sensitivity"] = "1.0";
                controlValues["invert_y"] = "0";
                controlValues["wheel_invert"] = "0";
                controlValues["vehicle_auto_center"] = "1";
                controlValues["keyboard_driving"] = "0";
                controlValues["ads_sensitivity"] = "1.0";
                controlValues["lmb_melee"] = "0";
                controlValues["flight_mouse"] = "0";
                foreach (ControlBindDef def in F10SettingsCatalog.ControlBindings)
                    controlValues[def.Key] = def.ModernDefault;
                if (tabBuilt[3]) SyncControlWidgetsFromState();
            }
            finally { loading = prevLoading; }
            controlsDirty = true;
            MarkUnsaved();
            UpdateSummaryBadges();
            ShowStatus(UiLang.Tr("已恢复默认控制设置（需点击保存或启动后写入 controls.ini）。"), Theme.Accent);
        }

        const string UsLetters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        string printedLetters = UsLetters;

        [DllImport("user32.dll", ExactSpelling = true)]
        static extern uint MapVirtualKeyW(uint code, uint mapType);

        // 与 cinder_core::pad::LETTER_POSITIONS 一致。配置保存美式位置，文本框显示本机键帽。
        void SetPhysicalKeys(bool enabled)
        {
            string positions = "QWERYIASDFHJKLZXC";
            byte[] scans = { 0x10, 0x11, 0x12, 0x13, 0x15, 0x17, 0x1E, 0x1F, 0x20, 0x21, 0x23, 0x24, 0x25, 0x26, 0x2C, 0x2D, 0x2E };
            char[] letters = UsLetters.ToCharArray();
            if (enabled)
                for (int i = 0; i < scans.Length; i++)
                {
                    uint vk = MapVirtualKeyW(scans[i], 3); // MAPVK_VSC_TO_VK_EX
                    if (vk >= 'A' && vk <= 'Z') letters[positions[i] - 'A'] = (char)vk;
                }
            string next = letters.Distinct().Count() == 26 ? new string(letters) : UsLetters;
            if (next == printedLetters) return;
            printedLetters = next;
            bool prevLoading = loading;
            loading = true;
            try
            {
                foreach (var pair in ctrlBindBoxes)
                {
                    string value;
                    if (controlValues.TryGetValue(pair.Key, out value))
                        pair.Value.Text = TranslateBinding(value, false);
                }
            }
            finally { loading = prevLoading; }
        }

        string TranslateBinding(string text, bool toStorage)
        {
            if (printedLetters == UsLetters || string.IsNullOrEmpty(text)) return text;
            string[] parts = text.Split(',');
            for (int i = 0; i < parts.Length; i++)
            {
                string token = parts[i].Trim();
                if (token.Length != 1) continue;
                char key = char.ToUpperInvariant(token[0]);
                if (key < 'A' || key > 'Z') continue;
                char mapped = toStorage ? UsLetters[printedLetters.IndexOf(key)] : printedLetters[key - 'A'];
                if (mapped != key) parts[i] = parts[i].Replace(token[0], mapped);
            }
            return string.Join(",", parts);
        }

        void CaptureKeyFor(ControlBindDef def, TextBox targetBox)
        {
            using (var dialog = new KeyCaptureForm(def.Label, appIcon, appSmallIcon))
            {
                if (dialog.ShowDialog(this) == DialogResult.OK && !string.IsNullOrEmpty(dialog.CapturedToken))
                {
                    controlValues[def.Key] = TranslateBinding(dialog.CapturedToken, true);
                    controlValues["profile"] = "custom";
                    targetBox.Text = dialog.CapturedToken;
                    controlsDirty = true;
                    SetComboByValue(ctrlProfile, "custom");
                    MarkUnsaved();
                    UpdateSummaryBadges();
                    ShowStatus(UiLang.T("已捕获按键：", "Captured key: ") + def.Label + " = " + dialog.CapturedToken, Theme.Accent);
                }
            }
        }

        void SaveAllSettings()
        {
            SaveSettings(null);
        }

        Dictionary<string, string> ReadOptionControls()
        {
            var options = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
            {
                { "stream_budget", budget.Text.Trim().ToLowerInvariant() },
                { "card_budget", cardBudget.Text.Trim().ToLowerInvariant() },
                { "fsr_fg_version", GetComboValue(fsrFgVersion, "default") },
                { "fsr_proxy", fsrProxy.Checked ? "on" : "off" },
                { "input", InputValues[Math.Max(0, input.SelectedIndex)] },
                { "prompts", PromptValues[Math.Max(0, prompts.SelectedIndex)] },
                { "preload_threads", threads.SelectedIndex <= 0 ? "default" : (string)threads.SelectedItem },
                { "gpu_queue", QueueValues[Math.Max(0, gpuQueue.SelectedIndex)] },
                { "low_ram_guard", lowRamGuard.Checked ? "on" : "off" },
                { "frame_pacing", FramePacingValues[Math.Max(0, framePacing.SelectedIndex)] },
                { "even_pacing", FramePacingValues[Math.Max(0, framePacing.SelectedIndex)] == "off" ? "off" : "on" },
                { "swapchain_buffers", SwapchainBufferValues[Math.Max(0, swapchainBuffers.SelectedIndex)] },
                { "xefg_mult", XefgMultValues[Math.Max(0, xefgMult.SelectedIndex)] },
                { "xefg_unlock", xefgMult.SelectedIndex > 0 && xefgUnlock.Checked ? "on" : "off" },
                { "xefg_pacing", xefgPacing.Checked ? "on" : "off" },
                { "anisotropy", AnisotropyValues[Math.Max(0, anisotropy.SelectedIndex)] },
                { "fsr_version", FsrVersionValues[Math.Max(0, fsrVersion.SelectedIndex)] },
                { "rt_stage_post_build", AutoOnOffValues[Math.Max(0, rtStagePostBuild.SelectedIndex)] },
                { "placed_unmap_evict", placedUnmapEvict.Checked ? "on" : "off" },
                { "record_pool", recordPool.Checked ? "on" : "off" },
                { "d16_depth_bias", d16DepthBias.Checked ? "on" : "off" },
                { "mvfg_interface", mvfgInterface.Checked ? "on" : "off" },
                { "driver_cache_warm", AutoOnOffValues[Math.Max(0, driverCacheWarm.SelectedIndex)] },
                { "crash_dump", crashDump.Checked ? "on" : "off" },
                { "physical_keys", physicalKeys.Checked ? "on" : "off" },
                { "pause_menu", pauseMenu.Checked ? "on" : "off" },
                { "large_pages", GetComboValue(largePages, "off") },
                { "d3d12_dred", d3d12Dred.Checked ? "on" : "off" },
                { "pack_copies", GetComboValue(packCopies, "off") },
                { "owned_slab", ownedSlab.Checked ? "on" : "off" },
                { "session_watch", sessionWatch.Checked ? "on" : "off" },
                { "residency_alias_pool", residencyAliasPool.Checked ? "on" : "off" },
                { "pipeline_wait_ms", pipelineWaitMs },
                { "keep_world_load", keepWorldLoad },
                { "wait_spin_us", GetComboValue(waitSpin, "50") },
                { "audio_lock", audioLock.Checked ? "on" : "off" },
                { "dstorage_staging_mb", GetComboValue(dstorageStaging, "128") },
                { "kept_mips_mb", GetComboValue(keptMips, "default") },
                { "hide_pipeline_banner", hidePipelineBanner.Checked ? "on" : "off" },
                { "record_priority_level", RecordPriorityLevelValues[Math.Max(0, recordPriorityLevel.SelectedIndex)] },
                { "copy_enhanced_barrier", CopyEnhancedBarrierValues[Math.Max(0, copyEnhancedBarrier.SelectedIndex)] },
                { "amd_fast_fp", AmdFastFpValues[Math.Max(0, amdFastFp.SelectedIndex)] },
                { "native_fp16", NativeFp16Values[Math.Max(0, nativeFp16.SelectedIndex)] },
                { "retire_hold_heaps", AutoOnOffValues[Math.Max(0, retireHoldHeaps.SelectedIndex)] },
                { "dstorage_priority", DstoragePriorityValues[Math.Max(0, dstoragePriority.SelectedIndex)] },
                { "subrender_tls_cache", subrenderTlsCache.Checked ? "on" : "off" },
                { "rt_update_cache", rtUpdateCache.Checked ? "on" : "off" },
                { "staging_gpu_upload", stagingGpuUpload.Checked ? "on" : "off" },
                { "subrender_order", subrenderOrder.Checked ? "on" : "off" },
                { "async_gamesave", asyncGamesave.Checked ? "on" : "off" },
                { "warm_compute", warmCompute.Checked ? "on" : "off" },
                { "gi_reflect_fix", giReflectFix.Checked ? "on" : "off" },
                { "amd_plain_branches", amdPlainBranches.Checked ? "on" : "off" },
                { "dualsense_bluetooth", GetComboValue(dualsenseBluetooth, "off") },
                { "dualsense_triggers", AutoOnOffValues[Math.Max(0, dualsenseTriggers.SelectedIndex)] },
                { "dualsense_trigger_style", DualSenseTriggerStyleValues[Math.Max(0, dualsenseTriggerStyle.SelectedIndex)] },
                { "dualsense_haptics", AutoOnOffValues[Math.Max(0, dualsenseHaptics.SelectedIndex)] },
                { "dualsense_speaker", AutoOnOffValues[Math.Max(0, dualsenseSpeaker.SelectedIndex)] },
                { "dualsense_speaker_db", DualSenseSpeakerDbValues[Math.Max(0, dualsenseSpeakerDb.SelectedIndex)] },
                { "dualsense_police_radio", AutoOnOffValues[Math.Max(0, dualsensePoliceRadio.SelectedIndex)] },
                { "dualsense_lowpass", AutoOnOffValues[Math.Max(0, dualsenseLowpass.SelectedIndex)] },
                { "dualsense_speed_limiter", AutoOnOffValues[Math.Max(0, dualsenseSpeedLimiter.SelectedIndex)] },
                { "dualsense_trigger_l2", DualSenseSideIntensityValues[Math.Max(0, dualsenseTriggerL2.SelectedIndex)] },
                { "dualsense_trigger_r2", DualSenseSideIntensityValues[Math.Max(0, dualsenseTriggerR2.SelectedIndex)] },
                { "tree_trace", treeTrace.Checked ? "on" : "off" },
                { "tree_handoff", treeHandoff.Checked ? "on" : "off" },
                { "tree_lod_scale", GetComboValue(treeLodScale, "1") },
                { "tree_request_margin", treeRequestMargin.Text.Trim().ToLowerInvariant() },
                { "gpu_progress", gpuProgress.Checked ? "on" : "off" },
                { "stream_trace", streamTrace.Checked ? "on" : "off" },
                { "precompile_guard", AutoOnOffValues[Math.Max(0, precompileGuard.SelectedIndex)] },
                { "dstorage_budget", GetComboValue(dstorageBudget, "auto") },
                { "staging_pool_mb", GetComboValue(stagingPoolMb, "auto") },
                { "staging_threshold_mb", GetComboValue(stagingThresholdMb, "auto") },
                { "console_preset", GetComboValue(consolePreset, "default") },
                { "rain_fix", rainFix.Checked ? "on" : "off" },
                { "gi_downgrade_fix", giDowngradeFix.Checked ? "on" : "off" },
                { "water_disturber_order", waterDisturberOrder.Checked ? "on" : "off" },
                { "heat_haze", heatHaze.Checked ? "on" : "off" },
                { "opt_occlusion", GetComboValue(optOcclusion, "auto") },
                { "sound_threads", soundThreads.Checked ? "on" : "off" },
                { "mip_bias", GetComboValue(mipBias, "auto-soft") },
                { "fsr_custom_path", fsrCustomPath.Text.Trim() },
                { "dlss_preset", GetComboValue(dlssPreset, "auto") },
                { "dlss_bias_mask", GetComboValue(dlssBiasMask, "auto") },
                { "fg_camera_mode", GetComboValue(fgCameraMode, "real") },
                { "mfg_unlocker", GetComboValue(mfgUnlocker, "auto") },
                { "fg_backend", GetComboValue(fgBackend, "auto") },
                { "neural_rendering", neuralRendering.Checked ? "on" : "off" },
                { "nr_scale", GetComboValue(nrScale, "1.0") },
                { "nr_reuse", GetComboValue(nrReuse, "0") },
                { "pager_decommit", pagerDecommit.Checked ? "on" : "off" },
                { "tex_keep_hot", texKeepHot.Checked ? "on" : "off" },
                { "vram_reserve", GetComboValue(vramReserve, "auto") },
                { "clean_shadows", GetComboValue(cleanShadows, "auto") },
                { "frame_latency", GetComboValue(frameLatency, "default") },
                { "early_depth_recover", earlyDepthRecover.Checked ? "on" : "off" },
                { "wave_uniform_opt", waveUniformOpt.Checked ? "on" : "off" },
                { "title_priority_max", GetComboValue(titlePriorityMax, "off") },
                { "remap_read_backoff", remapReadBackoff.Checked ? "on" : "off" },
                { "xmem_reject_small_2m", xmemRejectSmall2m.Checked ? "on" : "off" },
                { "rdna3_wire_no_conservative", GetComboValue(rdna3WireNoConservative, "off") },
                { "rdna3_lod_crossfade", GetComboValue(rdna3LodCrossfade, "off") },
                { "tex_block_mb", GetComboValue(texBlockMb, "default") },
                { "sparse_retain", sparseRetain.Checked ? "on" : "off" },
                { "async_log", asyncLog.Checked ? "on" : "off" },
                { "gpu_pools", optGpuPools.Checked ? "auto" : "off" },
                { "rt_reflections", optRtReflections.Checked ? "off" : "default" },
                { "rt_lighting", optRtLighting.Checked ? "off" : "default" },
                { "rt_shadows", optRtShadows.Checked ? "off" : "default" },
                { "sun_atlas", optSunAtlas.Checked ? "on" : "off" },
                { "cable_aa", cableAa.Checked ? "on" : "off" },
                { "key_pedals", keyPedals.Checked ? "on" : "off" },
                { "pad_awake", padAwake.Checked ? "on" : "off" },
                { "retail_guards", retailGuards.Checked ? "on" : "off" },
                { "no_mods", noMods.Checked ? "on" : "off" },
                { "pad_disconnect", DisconnectModes[Math.Max(0, padDisconnect.SelectedIndex)] },
                { "rt_compact_prebuilt", rtCompactPrebuilt.Checked ? "on" : "off" },
                { "alias_tiled_amd", GetComboValue(aliasTiledAmd, "off") },
                { "alias_overlap_limit", GetComboValue(aliasOverlapLimit, "default") },
                { "cpu_priority", CpuPriorityValues[Math.Max(0, cpuPriority.SelectedIndex)] },
                { "display_mode", DisplayModeValues[Math.Max(0, displayMode.SelectedIndex)] }
            };
            foreach (string key in RuntimeKeys) options[key]=GetVal(runtimeValues,key,RuntimeDefault(key));
            return options;
        }

        // Build the pending settings once. Cancelling the launch must not write any file.
        bool SaveSettings(Func<List<string>, bool> confirm, bool recovery = false)
        {
            if (!RuntimeExists()) throw new InvalidOperationException(UiLang.Tr("找不到内置运行文件（请确认 .\\Cinder\\bin\\cinder.exe 存在）。"));
            if (runningProcess != null) throw new InvalidOperationException(UiLang.Tr("请等游戏退出后再保存设置。"));

            string folder = ValidFolder(game.Text, LauncherDirectory);
            if (folder == null) throw new InvalidOperationException(UiLang.Format("请先选择包含 {0} 的游戏目录。", "Please select the game folder containing {0}.", GameExe));

            // Re-read the file before saving so controls that were not edited leave disk values intact.
            var currentDiskOpt = ReadIniFlat(OptionsPath);
            foreach (string key in ManualOptionKeys)
            {
                string manual;
                if (currentDiskOpt.TryGetValue(key, out manual)) ValidateOptionValue(key, manual.Trim().ToLowerInvariant());
            }
            var proposed = ReadOptionControls();
            var optChanges = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            var effectiveOptions = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (var option in proposed)
            {
                string key = option.Key;
                // A broken external set must never prevent a one-session recovery.
                // Keep any on-disk path intact and skip external file probes.
                if (recovery && (RuntimeKeys.Contains(key) || key=="fsr_proxy" || key=="fsr_custom_path")) {
                    effectiveOptions[key]=RecoveryValue(key);
                    continue;
                }
                bool edited = dirtyOptionKeys.Contains(key) || option.Value != loadedOptionValues[key];
                string value = option.Value;
                if (edited)
                {
                    ValidateOptionValue(key, value);
                    optChanges[key] = value;
                }
                else if (currentDiskOpt.TryGetValue(key, out value))
                {
                    if (key == "pad_disconnect" && !IsValidOptionValue(key, value.Trim().ToLowerInvariant()))
                    {
                        value = "normal";
                        optChanges[key] = value;
                    }
                    value = string.Equals(key, "fsr_custom_path", StringComparison.OrdinalIgnoreCase)
                        ? value.Trim()
                        : value.Trim().ToLowerInvariant();
                    ValidateOptionValue(key, value);
                }
                else
                {
                    continue;
                }
                effectiveOptions[key] = value;
            }
            if (currentDiskOpt.ContainsKey("drop_pause") && !optChanges.ContainsKey("pad_disconnect"))
            {
                string mode = DisconnectModes[DisconnectIndex(currentDiskOpt)];
                optChanges["pad_disconnect"] = mode;
                effectiveOptions["pad_disconnect"] = mode;
            }
            // Older configurations enabled the patch even at 2x. Never carry that permission forward.
            if (GetVal(effectiveOptions, "xefg_mult", "2") == "2" && GetVal(effectiveOptions, "xefg_unlock", "off") == "on")
            {
                optChanges["xefg_unlock"] = "off";
                effectiveOptions["xefg_unlock"] = "off";
            }
            string stream = GetVal(effectiveOptions, "stream_budget", "default");
            string cardCap = GetVal(effectiveOptions, "card_budget", "default");

            string targetSettingsIni = EnsureSettingsIniPath();
            bool settingsFileExists = File.Exists(targetSettingsIni);
            RefreshAutomaticResolution();
            var pending = ReadSettingsIni(targetSettingsIni);
            string diskSize = GetVal(pending, "resolution", "default");
            bool resolutionEdited = dirtySettingKeys.Contains("resolution");
            // Respect changes made outside the launcher since the last load.
            string choice = !resolutionEdited && !diskSize.Equals(loadedDiskResolution, StringComparison.OrdinalIgnoreCase)
                ? diskSize : GetSettingValue("resolution");
            bool followDisplay = choice.Equals("default", StringComparison.OrdinalIgnoreCase);
            string outputSize = followDisplay ? automaticResolution : choice;
            var sectionedUpdates = new Dictionary<string, Dictionary<string, string>>(StringComparer.OrdinalIgnoreCase);
            var migrated = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (string key in new[] { "frame_rate", "hdr" })
            {
                string raw;
                if (!currentDiskOpt.TryGetValue(key, out raw)) continue;
                string value = raw.Trim().ToLowerInvariant();
                string fallback = key == "hdr" ? "off" : "default";
                if (value == fallback) continue;
                if (!dirtySettingKeys.Contains(key) && !IsValidOptionValue(key, value))
                {
                    ValidateOptionValue(key, value);
                    continue;
                }
                if (!dirtySettingKeys.Contains(key)) migrated[key] = value;
                optChanges[key] = fallback;
            }

            foreach (SettingDef def in PersistedSettings)
            {
                string value;
                if (!migrated.TryGetValue(def.Key, out value))
                {
                    if (def.Key == "resolution")
                    {
                        if (settingsFileExists && outputSize.Equals(diskSize, StringComparison.OrdinalIgnoreCase)) continue;
                        value = outputSize;
                    }
                    else
                    {
                        if (settingsFileExists && !dirtySettingKeys.Contains(def.Key)) continue;
                        value = GetSettingValue(def.Key);
                    }
                }
                Dictionary<string, string> secMap;
                if (!sectionedUpdates.TryGetValue(def.Section, out secMap))
                {
                    secMap = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                    sectionedUpdates[def.Section] = secMap;
                }
                secMap[def.Key] = value;
            }

            foreach (var section in sectionedUpdates.Values)
                foreach (var item in section) pending[item.Key] = item.Value;
            string external = GetVal(effectiveOptions,"fsr_custom_path","");
            if (external.Length>0 && GetVal(effectiveOptions,"fsr_disable_custom","off")!="on" && CheckExternalFsr(external) &&
                (GetVal(effectiveOptions,"fsr_proxy","off")!="on" || FsrSafetyKeys.Any(k => GetVal(effectiveOptions,k,RuntimeDefault(k))!="off") ||
                 GetVal(pending,"hdr","off")=="on" || GetVal(pending,"frame_generator","default")!="fsr" ||
                 GetVal(pending,"frame_generation","default")!="2x"))
                throw new InvalidOperationException(UiLang.T("请在外置 FSR 预检中选择安全联动，或恢复默认官方 FSR。","Link safely in external FSR checks or restore official FSR."));
            if (confirm != null)
            {
                var risks = CollectLaunchRisks(pending, effectiveOptions);
                if (risks.Count > 0 && !confirm(risks)) return false;
            }

            // Save F10 before clearing migrated frame_rate / hdr overrides.
            if (sectionedUpdates.Count > 0)
                WriteSectionedIni(targetSettingsIni, sectionedUpdates);
            if (optChanges.Count > 0)
                WriteFlatIni(OptionsPath, optChanges);

            // 3. game-dir.txt
            WriteText(GameDirFile, folder + Environment.NewLine, true);

            // 4. controls.ini (仅在用户修改过控制页时写入，避免覆盖手改的灵敏度等参数)
            if (controlsDirty)
            {
                var ctrlChanges = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
                {
                    { "profile", GetVal(controlValues, "profile", "modern") },
                    { "sensitivity", GetVal(controlValues, "sensitivity", "1.0") },
                    { "invert_y", GetVal(controlValues, "invert_y", "0") },
                    { "wheel_invert", GetVal(controlValues, "wheel_invert", "0") },
                    { "vehicle_auto_center", GetVal(controlValues, "vehicle_auto_center", "1") },
                    { "keyboard_driving", GetVal(controlValues, "keyboard_driving", "0") },
                    { "ads_sensitivity", GetVal(controlValues, "ads_sensitivity", "1.0") },
                    { "lmb_melee", GetVal(controlValues, "lmb_melee", "0") },
                    { "flight_mouse", GetVal(controlValues, "flight_mouse", "0") }
                };
                foreach (ControlBindDef def in F10SettingsCatalog.ControlBindings)
                {
                    string raw = GetVal(controlValues, def.Key, def.ModernDefault).Trim();
                    ctrlChanges[def.Key] = raw.Length > 0 ? raw : "none";
                }
                WriteFlatIni(ControlsPath, ctrlChanges);
                controlsDirty = false;
                UpdateControlsFileStatusLabel();
            }

            // The game reads a concrete size. Keep the user's automatic/manual intent separately.
            state.SetAttributeValue("auto_resolution", followDisplay ? outputSize : "manual");
            PersistState(folder, true);
            loadedDiskResolution = outputSize;
            if (choice != GetSettingValue("resolution"))
            {
                SetSettingComboValue("resolution", choice);
                UpdateSettingRowAppearance("resolution");
                UpdateModifiedCounters();
                UpdateSummaryBadges();
                UpdateLivePipelinePreview();
            }
            game.Text = folder;
            DiscardPresetSnapshot();
            dirtySettingKeys.Clear();
            dirtyOptionKeys.Clear();
            loadedOptionValues = proposed;
            ClearUnsaved();
            int streamMb = 0;
            int cardMb = 0;
            bool hasStreamMb = !stream.Equals("default", StringComparison.OrdinalIgnoreCase) && int.TryParse(stream, out streamMb);
            bool hasCardMb = !cardCap.Equals("default", StringComparison.OrdinalIgnoreCase) && int.TryParse(cardCap, out cardMb);
            if (hasStreamMb && streamMb < 2000)
                ShowStatus(UiLang.Tr("已保存，但流式预算低于 2000 MB 可能导致纹理缺失或 +0x2279daa 崩溃，建议保持 default。"), Theme.WarnText);
            else if (hasStreamMb && hasCardMb && streamMb > cardMb)
                ShowStatus(UiLang.Format("已保存，但流式预算 ({0} MB) 高于显存上限 ({1} MB)，建议调整。", "Saved, but stream budget ({0} MB) exceeds VRAM cap ({1} MB); consider adjusting.", streamMb, cardMb), Theme.WarnText);
            else
                ShowStatus(UiLang.Tr("已保存全部运行参数与 F10 设置。"), Theme.Accent);
            return true;
        }

        void MergeDiskF10SettingsAfterExit()
        {
            DiscardPresetSnapshot();
            string targetSettingsIni = EnsureSettingsIniPath();
            var diskF10 = ReadSettingsIni(targetSettingsIni);
            var diskOptions = ReadIniFlat(OptionsPath);
            bool prevLoading = loading;
            loading = true;
            try
            {
                if (!dirtyOptionKeys.Contains("xefg_mult") && !dirtyOptionKeys.Contains("xefg_unlock"))
                {
                    int rate = Array.IndexOf(XefgMultValues, GetVal(diskOptions, "xefg_mult", "2").Trim());
                    xefgMult.SelectedIndex = Math.Max(0, rate);
                    xefgUnlock.Checked = rate > 0 && GetVal(diskOptions, "xefg_unlock", "off").Equals("on", StringComparison.OrdinalIgnoreCase);
                    loadedOptionValues["xefg_mult"] = XefgMultValues[xefgMult.SelectedIndex];
                    loadedOptionValues["xefg_unlock"] = xefgUnlock.Checked ? "on" : "off";
                }
                foreach (SettingDef def in PersistedSettings)
                {
                    if (dirtySettingKeys.Contains(def.Key)) continue;
                    string val = GetVal(diskF10, def.Key, "default");
                    if (def.Key == "resolution") val = ReadResolutionChoice(val);
                    settingsValues[def.Key] = val;
                    SetSettingComboValue(def.Key, val);
                    UpdateSettingRowAppearance(def.Key);
                    if (string.Equals(def.Key, "frame_rate", StringComparison.OrdinalIgnoreCase))
                        SetComboByValue(rateRun, val);
                    else if (string.Equals(def.Key, "hdr", StringComparison.OrdinalIgnoreCase))
                        hdrOutput.Checked = string.Equals(val, "on", StringComparison.OrdinalIgnoreCase);
                }
            }
            finally { loading = prevLoading; }

            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1]) ReflowPictureGroups();
            if (tabBuilt[2]) ApplyUntestedFilter();
        }

        List<string> CollectLaunchRisks(Dictionary<string, string> effectiveF10, Dictionary<string, string> options)
        {
            var risks = new List<string>();
            string resolution = GetVal(effectiveF10, "resolution", "default");
            if (!F10SettingsCatalog.PictureSettings.First(d => d.Key == "resolution").Choices.Any(c => c.Value.Equals(resolution, StringComparison.OrdinalIgnoreCase)))
                risks.Add(UiLang.Format("• 不支持分辨率 {0}，请重新选择分辨率。", "• Unsupported resolution {0}. Choose a supported resolution.", resolution));
            string stream = GetVal(options, "stream_budget", "default");
            string cardCap = GetVal(options, "card_budget", "default");
            int streamMb = 0;
            int cardMb = 0;
            bool hasStreamMb = !stream.Equals("default", StringComparison.OrdinalIgnoreCase) && int.TryParse(stream, out streamMb);
            bool hasCardMb = !cardCap.Equals("default", StringComparison.OrdinalIgnoreCase) && int.TryParse(cardCap, out cardMb);

            if (hasStreamMb && streamMb < 2000)
                risks.Add(UiLang.Format("• 流式预算仅设为 {0} MB（低于 2000 MB 易导致纹理缺失或 +0x2279daa 崩溃，建议保持 default）。", "• Stream budget is only {0} MB (values below 2000 MB risk missing textures or +0x2279daa crashes; keep default).", streamMb));
            if (hasStreamMb && hasCardMb && streamMb > cardMb)
                risks.Add(UiLang.Format("• 流式预算 ({0} MB) 高于显存上限 ({1} MB)，可能导致显存分配紧张。", "• Stream budget ({0} MB) exceeds VRAM cap ({1} MB), which may cause VRAM allocation pressure.", streamMb, cardMb));

            string keepGraphics = GetVal(effectiveF10, "keep_graphics_pipelines", "default");
            if (string.Equals(keepGraphics, "on", StringComparison.OrdinalIgnoreCase))
            {
                int ramGb = HardwareInfo.DetectTotalRamGb();
                if (ramGb > 0 && ramGb < 64)
                    risks.Add(UiLang.Format("• 检测到约 {0} GB 物理内存。全部图形管线常驻可能耗尽提交余量，建议在 F10 关闭「常驻图形管线」。历史热管线可单独保留。", "• Detected ~{0} GB physical RAM. Keeping all graphics pipelines resident may exhaust commit headroom; consider disabling Keep Graphics Pipelines in F10.", ramGb));
            }
            string up = (GetVal(effectiveF10, "upscaler", "default")).ToLowerInvariant();
            string fg = (GetVal(effectiveF10, "frame_generation", "default")).ToLowerInvariant();
            string fgGen = (GetVal(effectiveF10, "frame_generator", "default")).ToLowerInvariant();
            string hdrVal = (GetVal(effectiveF10, "hdr", "default")).ToLowerInvariant();
            string curDisplayMode = GetVal(options, "display_mode", "borderless");
            bool proxy = GetVal(options, "fsr_proxy", "off") == "on";
            bool fgOn = fg == "2x" || fg == "3x" || fg == "4x" || fg == "5x" || fg == "6x";
            bool fgMulti = fg == "3x" || fg == "4x" || fg == "5x" || fg == "6x";
            if (up == "xess" && !HasXeSrRuntime())
                risks.Add(UiLang.Tr("• Cinder\\bin 缺少 libxess.dll（或 bin\\xess\\libxess.dll），Intel XeSS 超分无法启用，建议改选 AMD FSR。"));
            if (GetVal(options, "neural_rendering", "off") == "on")
            {
                string problem = NeuralRenderingProblem();
                if (problem != null) risks.Add("• " + problem);
                else if (up != "default" && up != "fsr" && up != "xess")
                    risks.Add(UiLang.T("• 神经渲染需要 FSR 或 XeSS。", "• Neural rendering requires FSR or XeSS."));
            }
            if (up == "dlss" && HardwareInfo.IsAmd(detectedGpuName))
                risks.Add(UiLang.T("• 旧配置选择了 DLSS。请在画面预设中切换为自动、FSR 或 XeSS。", "• DLSS was selected previously. Switch to Auto, FSR or XeSS on the Picture page."));
            if (fgOn && isRadeon && fgGen == "dlss")
                risks.Add(UiLang.Tr("• Radeon 不支持 DLSS 帧生成。要关闭插帧，请把「帧生成」设为关。"));
            else if (fgOn && up == "off")
                risks.Add(UiLang.Format("• 已选择帧生成 ({0})，但超分辨率处于「关」状态，帧生成将不会生效。", "• Frame generation ({0}) is selected while Upscaler is Off; frame generation will not activate.", fg));
            else if (fgMulti && (fgGen == "fsr" || fgGen == "ditto"))
                risks.Add(UiLang.Format("• {0} 帧生成器最多支持 2x，当前所选 {1} 可能被忽略或降级（多倍建议改用 MVFG）。", "• {0} frame generator supports at most 2x; selected {1} may be ignored or downgraded (use MVFG for multi-frame).", fgGen.ToUpperInvariant(), fg));
            string xeRate = GetVal(options, "xefg_mult", "2");
            if (xeRate != "2" && GetVal(options, "xefg_unlock", "off") == "on")
                risks.Add(UiLang.Format("• 已允许 XeSS-FG {0}× 内存补丁，可能导致崩溃。补丁失败时回退到 2×。", "• XeSS-FG {0}x memory patch enabled. It may crash the game or fall back to 2x.", xeRate));
            else if (fgOn && fgGen == "xess" && (fgMulti || xeRate != "2"))
                risks.Add(UiLang.T("• XeSS-FG 默认 2×。更高倍率需在帧生成中单独选择并允许内存补丁。", "• XeSS-FG stays at 2x unless both a higher multiplier and the memory patch are selected under Frame Generation."));
            if (fgOn && fgGen == "xess" && hdrVal == "on")
                risks.Add(UiLang.Tr("• 此版本 XeSS-FG 需要 8 位 SDR，请关闭 HDR。"));
            if (fgOn && fgGen == "xess" && !HasXeRuntime())
                risks.Add(UiLang.Tr("• Cinder\\bin 缺少 libxess_fg.dll 或 libxell.dll，XeSS-FG 无法启用。"));
            if (fgOn && (fgGen == "fsr" || fgGen == "default") && !proxy)
                risks.Add(UiLang.Tr("• 已开启 FSR 帧生成，但「FSR 代理交换链」处于关闭状态，可能导致帧步调成对聚集、观感不流畅，建议在运行设置页勾选「FSR 代理交换链」。"));
            else if (fgOn && (fgGen == "fsr" || fgGen == "default") && proxy && hdrVal == "on")
                risks.Add(UiLang.Tr("• 已同时开启 HDR10 与「FSR 代理交换链」：AMD 代理交换链当前仅支持 8-bit SDR，开启 HDR10 时运行时会自动退回手动帧生成路径。"));
            if (fgOn && (fgGen == "fsr" || fgGen == "default") && proxy && curDisplayMode == "windowed")
                risks.Add(UiLang.Tr("• 已开启 FSR 代理交换链但显示模式为「窗口模式」，窗口边框导致客户区比例缩放时代理会退回手动模式，建议选「无边框全屏」。"));

            string treeQuality = (GetVal(effectiveF10, "tree_quality", "default")).ToLowerInvariant();
            if (treeQuality == "high" || treeQuality == "ultra")
                risks.Add(UiLang.Format(
                    "• 当前树木品质为 {0}。高档行车对照中观察到整树显隐，日常建议保持默认。",
                    "• Tree Quality is set to {0}. Whole-tree pop-in was observed in driving comparisons at higher settings. Stock is recommended for daily play.",
                    treeQuality));

            List<string> missingDlls = FindMissingExternalDlls();
            if (missingDlls.Count > 0)
            {
                bool win10MissingCore = IsWindows10OrOlder() && missingDlls.Any(d => d.IndexOf("D3D12Core.dll", StringComparison.OrdinalIgnoreCase) >= 0);
                if (win10MissingCore)
                    risks.Add(UiLang.Tr("• Windows 10 缺少外置 Cinder\\bin\\D3D12\\D3D12Core.dll（D3D12 Agility SDK），建议运行 Setup-Dependencies.ps1 -Download。"));
                else
                    risks.Add(UiLang.Format("• 缺少 {0} 个外置依赖 DLL（如 {1}），建议运行 Setup-Dependencies.ps1 -Download。", "• Missing {0} external dependency DLL(s) (e.g. {1}); run Setup-Dependencies.ps1 -Download.", missingDlls.Count, missingDlls[0]));
            }
            string srWarn;
            if (!CheckShaderReplaceStatus(out srWarn))
                risks.Add("• " + srWarn);
            if (fgOn && (fgGen == "dlss" || (!isRadeon && fgGen == "default")) && IsProcessRunning("RTSS"))
                risks.Add(UiLang.Tr("• 检测到 RTSS 正在运行且启用了 DLSS 帧生成，存在崩溃冲突风险；建议关闭 RTSS 或将 cinder.exe 检测级别设为 None。"));

            return risks;
        }

        bool ConfirmLaunch(List<string> risks)
        {
            return MessageBox.Show(this,
                UiLang.T("检测到以下可能影响稳定性的配置组合：\n\n", "The following configuration choices may affect stability:\n\n")
                + string.Join("\n", risks)
                + UiLang.T("\n\n是否保存并启动游戏？", "\n\nSave settings and launch the game anyway?"),
                UiLang.Tr("启动前配置确认"), MessageBoxButtons.YesNo, MessageBoxIcon.Warning) == DialogResult.Yes;
        }

        void Launch()
        {
            if (backupRunning)
            {
                ShowStatus(UiLang.T("正在备份存档，请稍后启动。", "Wait for save backup to finish."), Theme.WarnText);
                return;
            }
            List<string> missingDlls = FindMissingExternalDlls();
            if (missingDlls.Count > 0)
            {
                PromptForMissingExternalDlls(missingDlls, true);
                return;
            }
            bool recovery = false;
            if (offerRecovery && !preload.Checked)
            {
                DialogResult choice = MessageBox.Show(this,
                    UiLang.T("上次运行异常结束。是否仅本次关闭 Cinder 加载的 Mod、训练器、蓝牙音频、稀疏映射保留、外置 FSR 与代理和实验渲染覆盖？\n\n保留预设、用户脚本和存档路径。选「否」按当前配置运行。",
                        "The previous run failed. Disable Cinder-loaded mods, trainer, Bluetooth audio, tile retention, external FSR, proxy and experimental rendering overrides for this run?\n\nPresets, user scripts and save paths stay in place. Choose No for a normal launch."),
                    UiLang.T("异常退出后重试", "Retry after a failed run"), MessageBoxButtons.YesNoCancel, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2);
                if (choice == DialogResult.Cancel) return;
                recovery = choice == DialogResult.Yes;
            }
            if (!SaveSettings(ConfirmLaunch, recovery)) return;
            string script = Path.Combine(CinderRoot, "bin", "launch.ps1");
            string shell = Path.Combine(Environment.SystemDirectory, "WindowsPowerShell", "v1.0", "powershell.exe");
            string args = "-NoProfile -ExecutionPolicy Bypass -File \"" + script + "\"";
            if (mode.SelectedIndex == 0) args += " -SeriesS";
            if (intro.Checked) args += " -Intro";
            bool warmOnly = preload.Checked;
            if (warmOnly) args += " -Preload";
            bool diagnosing = !warmOnly && diagnoseGpu.Checked;
            if (diagnosing) args += " -DiagnoseGpu";
            if (recovery) args += " -Recovery";

            var process = new Process
            {
                StartInfo = new ProcessStartInfo(shell, args)
                {
                    WorkingDirectory = CinderRoot,
                    UseShellExecute = false,
                    CreateNoWindow = true,
                    RedirectStandardError = true
                }
            };
            var errors = new StringBuilder();
            process.ErrorDataReceived += delegate(object sender, DataReceivedEventArgs e)
            {
                if (e.Data == null) return;
                lock (errors) if (errors.Length < 4096) errors.AppendLine(e.Data);
            };
            process.Exited += delegate
            {
                process.WaitForExit();
                if (IsDisposed || !IsHandleCreated) { process.Dispose(); return; }
                try
                {
                    BeginInvoke(new Action(delegate
                    {
                        int code = process.ExitCode;
                        bool manualStop = stopRequestedByUser;
                        if (!warmOnly) offerRecovery = !manualStop && code != 0;
                        runningProcess = null;
                        runStartedAt = null;
                        stoppingGame = false;
                        stopRequestedByUser = false;
                        bool shouldRestore = minimizedForGame;
                        minimizedForGame = false;
                        process.Dispose();
                        if (shouldRestore && WindowState == FormWindowState.Minimized)
                        {
                            WindowState = FormWindowState.Normal;
                            Activate();
                        }
                        bool syncedAfterExit = false;
                        string reloadError = null;
                        try
                        {
                            if (!hasUnsavedChanges) LoadAllSettings();
                            else MergeDiskF10SettingsAfterExit();
                            syncedAfterExit = true;
                        }
                        catch (Exception ex)
                        {
                            reloadError = ex.Message;
                        }
                        finally
                        {
                            UpdateButtons();
                        }

                        if (!string.IsNullOrEmpty(reloadError))
                        {
                            ShowStatus(UiLang.T("游戏已退出，但刷新 F10 设置失败：", "Game exited, but reloading F10 settings failed: ") + reloadError, Theme.WarnText);
                        }
                        else if (manualStop)
                        {
                            ShowStatus(UiLang.Tr("游戏已手动关闭。"), Theme.InkSecondary);
                        }
                        else if (code == 0)
                        {
                            ShowStatus(UiLang.Tr(warmOnly ? "预编译进程已结束。" : (syncedAfterExit ? "游戏进程已退出，已同步最新 F10 设置。" : "游戏进程已退出。")), Theme.InkSecondary);
                        }
                        else
                        {
                            if (code == unchecked((int)0x887A0005) || code == unchecked((int)0x887A0006))
                            {
                                ShowStatus(UiLang.Format("GPU 设备丢失（0x{0}）。可开启 GPU 崩溃诊断后复现并打包日志。",
                                    "GPU lost (0x{0}). Enable GPU diagnostics, reproduce and zip logs.", code.ToString("X8")), Theme.WarnText);
                            }
                            else
                                ShowStatus(UiLang.Format("运行失败，退出码 {0}。请查看日志。", "Launch failed with exit code {0}. Check play.log.", code), Theme.WarnText);
                            if (errors.Length > 0)
                                MessageBox.Show(this, errors.ToString(), UiLang.Tr("启动脚本输出"), MessageBoxButtons.OK, MessageBoxIcon.Warning);
                        }
                    }));
                }
                catch (InvalidOperationException) { process.Dispose(); }
            };
            try { process.Start(); }
            catch { process.Dispose(); throw; }
            runningProcess = process;
            if (diagnosing) diagnoseGpu.Checked = false;
            runStartedAt = DateTime.UtcNow;
            stoppingGame = false;
            stopRequestedByUser = false;
            process.BeginErrorReadLine();
            process.EnableRaisingEvents = true;
            UpdateButtons();
            ShowStatus(diagnosing
                ? UiLang.T("本局 GPU 崩溃诊断已启用。退出后请打包日志。", "GPU diagnostics active for this run. Zip logs after exit.")
                : UiLang.Tr(warmOnly ? "预编译已启动，完成后会自动退出。" : "游戏已启动。点击右下角「运行中」可随时关闭游戏。"), Theme.Accent);
            if (!warmOnly && minimizeOnLaunch.Checked && WindowState != FormWindowState.Minimized)
            {
                minimizedForGame = true;
                WindowState = FormWindowState.Minimized;
            }
            else
            {
                minimizedForGame = false;
            }
        }

        void RequestStopGame()
        {
            Process proc = runningProcess;
            if (proc == null || stoppingGame) return;

            DialogResult confirm = MessageBox.Show(
                this,
                UiLang.Tr("确定要关闭正在运行的游戏吗？\n\n将先尝试正常关闭游戏窗口，并最多等待 10 秒完成挂起、异步存档落盘与日志保存；若超时仍未退出将强制结束进程树（强制结束可能导致最后一次尚未落盘的进度丢失）。"),
                UiLang.Tr("关闭游戏"),
                MessageBoxButtons.YesNo,
                MessageBoxIcon.Question);
            if (confirm != DialogResult.Yes) return;

            stoppingGame = true;
            stopRequestedByUser = true;
            UpdateButtons();
            ShowStatus(UiLang.Tr("正在尝试正常关闭游戏窗口…"), Theme.WarnText);

            System.Threading.ThreadPool.QueueUserWorkItem(delegate
            {
                GameSession.Stop(proc);
            });
        }

        internal static string StripAnsi(string raw)
        {
            return string.IsNullOrEmpty(raw) ? "" : AnsiEscapeRegex.Replace(raw, "");
        }

        static readonly string[] ResolutionAspects = { "全部", "16:9", "16:10", "21:9", "32:9", "32:10" };

        static string AspectBucketOf(string size)
        {
            switch ((size ?? "").Trim().ToLowerInvariant())
            {
                case "3840x2160": case "3200x1800": case "2880x1620": case "2560x1440":
                case "2304x1296": case "2048x1152": case "1920x1080": case "1664x936":
                case "1600x900": case "1280x720": return "16:9";
                case "3200x2000": case "2880x1800": case "2560x1600": case "1920x1200":
                case "1680x1050": case "1440x900": case "1280x800": return "16:10";
                case "5120x2160": case "3840x1600": case "3440x1440": case "2560x1080": return "21:9";
                case "5120x1440": case "3840x1080": return "32:9";
                case "3840x1200": return "32:10";
                default: return "";
            }
        }

        static string ChooseDisplayResolution(Size display)
        {
            // Only output sizes accepted by the runtime. Prefer the closest aspect ratio, then largest fit.
            string best = "default";
            double bestError = double.MaxValue;
            int bestArea = 0;
            foreach (var option in F10SettingsCatalog.PictureSettings.First(d => d.Key == "resolution").Choices)
            {
                string[] parts = option.Value.Split('x');
                int w, h;
                if (parts.Length != 2 || !int.TryParse(parts[0], out w) || !int.TryParse(parts[1], out h)
                    || w > display.Width || h > display.Height) continue;
                if (w == display.Width && h == display.Height) return option.Value;
                double error = Math.Abs((double)w / h - (double)display.Width / display.Height);
                if (error < bestError || (error == bestError && w * h > bestArea))
                {
                    best = option.Value;
                    bestError = error;
                    bestArea = w * h;
                }
            }
            return best;
        }

        string ReadResolutionChoice(string raw)
        {
            loadedDiskResolution = raw;
            // On upgrade, only adopt an existing fixed value when it matches the detected output.
            string marker = GetRememberedValue("auto_resolution") ?? automaticResolution;
            return raw.Equals(marker, StringComparison.OrdinalIgnoreCase) ? "default" : raw;
        }

        string EffectiveResolution()
        {
            string value = GetSettingValue("resolution");
            return value.Equals("default", StringComparison.OrdinalIgnoreCase) ? automaticResolution : value;
        }

        void RefreshAutomaticResolution()
        {
            string next = ChooseDisplayResolution(HardwareInfo.PrimaryDisplayPixels());
            if (next == automaticResolution) return;
            automaticResolution = next;
            ApplyResolutionAspectFilter();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
        }

        void ApplyResolutionAspectFilter()
        {
            if (resolutionAspectFilter == null || filteringResolution) return;
            DarkComboBox combo;
            SettingDef def;
            if (!settingCombos.TryGetValue("resolution", out combo) || !settingDefs.TryGetValue("resolution", out def)) return;
            int index = Math.Max(0, resolutionAspectFilter.SelectedIndex);
            string saved = GetSettingValue("resolution");
            filteringResolution = true;
            try
            {
                combo.Items.Clear();
                foreach (SettingChoice choice in def.Choices)
                {
                    if (choice.Value == "default")
                    {
                        combo.Items.Add(automaticResolution == "default"
                            ? new SettingChoice("default", "默认（跟随主机）", "Default (console)")
                            : new SettingChoice("default", "默认（主屏 · " + automaticResolution + "）",
                                "Default (primary · " + automaticResolution + ")"));
                    }
                    else if (index == 0 || choice.Value.Equals(saved, StringComparison.OrdinalIgnoreCase)
                        || AspectBucketOf(choice.Value) == ResolutionAspects[index])
                        combo.Items.Add(choice);
                }
                if (!combo.Items.Cast<SettingChoice>().Any(c => c.Value.Equals(saved, StringComparison.OrdinalIgnoreCase)))
                    combo.Items.Add(new SettingChoice(saved, saved + "（不支持）", saved + " (unsupported)"));
                SetComboByValue(combo, saved);
                combo.Invalidate();
            }
            finally { filteringResolution = false; }
        }

        static List<string> ReadExternalDllRelativePaths()
        {
            string jsonPath = Path.Combine(LauncherDirectory, "external-dlls.json");
            var list = new List<string>();
            if (File.Exists(jsonPath))
            {
                try
                {
                    string json = File.ReadAllText(jsonPath, Encoding.UTF8);
                    foreach (Match m in Regex.Matches(json, "\"([^\"]+\\.dll)\"\\s*:", RegexOptions.IgnoreCase))
                        list.Add(m.Groups[1].Value);
                }
                catch { }
            }
            if (list.Count == 0) list.AddRange(ExternalDllFallbackList);
            return list;
        }

        static List<string> FindMissingExternalDlls()
        {
            var missing = new List<string>();
            foreach (string rel in ReadExternalDllRelativePaths())
            {
                string path = Path.Combine(CinderRoot, "bin", rel.Replace('/', Path.DirectorySeparatorChar));
                if (!File.Exists(path)) missing.Add(rel);
            }
            return missing;
        }

        void BeginBackgroundDependencyCheck()
        {
            if (dependencyCheckStarted || IsDisposed || !IsHandleCreated) return;
            dependencyCheckStarted = true;
            dependencyCheckInFlight = true;
            UpdateButtons();
            ShowStatus(UiLang.T("正在后台检查外置依赖…", "Checking external dependencies in the background…"), Theme.InfoText);

            Task<List<string>> check = Task.Factory.StartNew<List<string>>(FindMissingExternalDlls);
            check.ContinueWith(delegate(Task<List<string>> completed)
            {
                if (IsDisposed || !IsHandleCreated) return;
                try
                {
                    BeginInvoke(new Action(delegate
                    {
                        dependencyCheckInFlight = false;
                        UpdateButtons();
                        if (completed.IsCanceled || completed.IsFaulted)
                        {
                            string detail = completed.Exception == null ? "" : completed.Exception.GetBaseException().Message;
                            ShowStatus(UiLang.T("外置依赖检查失败：", "External dependency check failed: ") + detail, Theme.WarnText);
                            return;
                        }

                        List<string> missing = completed.Result ?? new List<string>();
                        if (missing.Count == 0)
                        {
                            ShowStatus(UiLang.T("外置依赖已就绪。", "External dependencies are ready."), Theme.Accent);
                            return;
                        }

                        PromptForMissingExternalDlls(missing, false);
                    }));
                }
                catch (InvalidOperationException) { }
            }, TaskScheduler.Default);
        }

        void PromptForMissingExternalDlls(List<string> missing, bool continueLaunch)
        {
            if (missing == null || missing.Count == 0) return;
            string prompt = UiLang.Format(
                "检测到缺少 {0} 个外置依赖 DLL（{1}）。\n\n是否立即由启动器调用 Setup-Dependencies.ps1 -Download 获取并校验？\n选择「否」后，游戏可能无法启动，或部分 DLSS / DirectX / Visual C++ 功能不可用。",
                "{0} external dependency DLL(s) are missing ({1}).\n\nWould you like the launcher to run Setup-Dependencies.ps1 -Download and verify them now?\nIf you choose No, the game may fail to start and some DLSS / DirectX / Visual C++ features may be unavailable.",
                missing.Count,
                string.Join(", ", missing.Take(4).ToArray()));
            DialogResult result = MessageBox.Show(this, prompt, UiLang.T("外置依赖缺失", "External dependencies missing"), MessageBoxButtons.YesNo, MessageBoxIcon.Warning);
            if (result == DialogResult.Yes)
            {
                RunSetupDependenciesDownload(continueLaunch);
            }
            else
            {
                ShowMissingDependencyWarning(missing);
            }
        }

        void ShowMissingDependencyWarning(List<string> missing)
        {
            if (missing == null || missing.Count == 0) return;
            string text = UiLang.Format(
                "已跳过外置依赖下载。当前仍缺少 {0} 个 DLL。游戏可能无法启动，或部分 DLSS / DirectX / Visual C++ 功能不可用。\n\n缺少：{1}",
                "External dependency download was skipped. {0} DLL(s) are still missing. The game may fail to start and some DLSS / DirectX / Visual C++ features may be unavailable.\n\nMissing: {1}",
                missing.Count,
                string.Join(", ", missing.ToArray()));
            ShowStatus(UiLang.T("外置依赖未就绪，启动游戏可能失败。", "External dependencies are incomplete. Launching may fail."), Theme.WarnText);
            MessageBox.Show(this, text, UiLang.T("外置依赖未就绪", "External dependencies incomplete"), MessageBoxButtons.OK, MessageBoxIcon.Warning);
        }

        static bool IsWindows10OrOlder()
        {
            try
            {
                using (RegistryKey key = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion"))
                {
                    if (key != null)
                    {
                        object v = key.GetValue("CurrentBuildNumber");
                        int build;
                        if (v != null && int.TryParse(v.ToString(), out build))
                            return build > 0 && build < 22000;
                    }
                }
            }
            catch { }
            return false;
        }

        void RunSetupDependenciesDownload(bool continueLaunch = false)
        {
            if (dependencyDownloadInFlight)
            {
                ShowStatus(UiLang.T("外置依赖正在下载，请稍候。", "External dependencies are already being downloaded."), Theme.InfoText);
                return;
            }
            string script = Path.Combine(LauncherDirectory, "Setup-Dependencies.ps1");
            if (!File.Exists(script))
            {
                MessageBox.Show(this, UiLang.T("未找到 Setup-Dependencies.ps1：", "Setup-Dependencies.ps1 not found: ") + script, UiLang.Tr("外置依赖安装"), MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return;
            }

            string shell = Path.Combine(Environment.SystemDirectory, "WindowsPowerShell", "v1.0", "powershell.exe");
            string args = "-NoProfile -ExecutionPolicy Bypass -File " + QuoteWindowsArg(script) + " -Download";
            dependencyDownloadInFlight = true;
            dependencyCheckInFlight = true;
            UpdateButtons();
            ShowStatus(UiLang.T("正在下载并校验外置依赖，请稍候…", "Downloading and verifying external dependencies…"), Theme.InfoText);

            Task<int> download = Task.Factory.StartNew<int>(delegate
            {
                var info = new ProcessStartInfo(shell, args)
                {
                    WorkingDirectory = LauncherDirectory,
                    UseShellExecute = false,
                    CreateNoWindow = true
                };
                using (Process process = Process.Start(info))
                {
                    if (process == null) throw new InvalidOperationException(UiLang.T("无法启动 PowerShell。", "Could not start PowerShell."));
                    process.WaitForExit();
                    return process.ExitCode;
                }
            });
            download.ContinueWith(delegate(Task<int> completed)
            {
                if (IsDisposed || !IsHandleCreated) return;
                try
                {
                    BeginInvoke(new Action(delegate
                    {
                        dependencyDownloadInFlight = false;
                        dependencyCheckInFlight = false;
                        UpdateButtons();

                        if (completed.IsCanceled || completed.IsFaulted)
                        {
                            string detail = completed.Exception == null ? "" : completed.Exception.GetBaseException().Message;
                            ShowStatus(UiLang.T("外置依赖下载失败：", "External dependency download failed: ") + detail, Theme.WarnText);
                            MessageBox.Show(this,
                                UiLang.T("启动 Setup-Dependencies.ps1 -Download 失败。请检查网络、官方源或改用 -Source 本地导入。",
                                    "Setup-Dependencies.ps1 -Download failed. Check the network and official sources, or use -Source for a local import."),
                                UiLang.T("外置依赖安装失败", "Dependency installation failed"), MessageBoxButtons.OK, MessageBoxIcon.Warning);
                            return;
                        }

                        List<string> remaining = FindMissingExternalDlls();
                        if (completed.Result != 0 || remaining.Count > 0)
                        {
                            string detail = completed.Result == 0
                                ? UiLang.Format("下载脚本已结束，但仍缺少 {0} 个 DLL。", "The script finished, but {0} DLL(s) are still missing.", remaining.Count)
                                : UiLang.Format("下载脚本退出码为 {0}。", "The download script exited with code {0}.", completed.Result);
                            ShowStatus(detail, Theme.WarnText);
                            MessageBox.Show(this,
                                detail + UiLang.T("\n\n请检查官方源，或使用 Setup-Dependencies.ps1 -Source <目录> 导入已准备好的文件。", "\n\nCheck the official sources, or use Setup-Dependencies.ps1 -Source <directory> to import prepared files."),
                                UiLang.T("外置依赖未完成", "Dependencies incomplete"), MessageBoxButtons.OK, MessageBoxIcon.Warning);
                            return;
                        }

                        ShowStatus(UiLang.T("外置依赖已下载并校验完成。", "External dependencies were downloaded and verified."), Theme.Accent);
                        if (continueLaunch) Launch();
                    }));
                }
                catch (InvalidOperationException) { }
            }, TaskScheduler.Default);
        }

        static string ExtractBuildCommit(string path)
        {
            if (!File.Exists(path)) return "";
            try
            {
                foreach (string line in File.ReadAllLines(path, Encoding.UTF8))
                {
                    string t = line.Trim();
                    if (t.StartsWith("CINDER_COMMIT:", StringComparison.OrdinalIgnoreCase))
                        return t.Substring("CINDER_COMMIT:".Length).Trim();
                }
            }
            catch { }
            return "";
        }

        static bool CheckShaderReplaceStatus(out string message)
        {
            string srDir = Path.Combine(CinderRoot, "bin", "shader-replace");
            if (!Directory.Exists(srDir))
            {
                message = UiLang.Tr("未找到 Cinder\\bin\\shader-replace 目录。");
                return false;
            }
            string[] markers = { "vodka-manifest.json", "manifest.vodka", "larp-version.txt", "revictory-manifest.json" };
            for (int i = 0; i < markers.Length; i++)
            {
                if (File.Exists(Path.Combine(srDir, markers[i])))
                {
                    message = UiLang.Format("着色器替换包检测到外部标记文件 {0}，与当前 Cinder 版本可能不匹配。", "Foreign pack marker {0} found in shader-replace; it may mismatch this Cinder build.", markers[i]);
                    return false;
                }
            }
            int dxilCount = 0;
            try { dxilCount = Directory.GetFiles(srDir, "*.dxil").Length; } catch { }
            if (dxilCount == 0)
            {
                message = UiLang.Tr("Cinder\\bin\\shader-replace 中没有 .dxil 文件。");
                return false;
            }
            string expected = ExtractBuildCommit(Path.Combine(CinderRoot, "BUILD.txt"));
            string found = ExtractBuildCommit(Path.Combine(srDir, "BUILD.txt"));
            if (expected.Length > 0 && found.Length > 0 && !string.Equals(expected, found, StringComparison.OrdinalIgnoreCase))
            {
                message = UiLang.Format("shader-replace BUILD.txt ({0}) 与 Cinder\\BUILD.txt ({1}) 不一致。", "shader-replace BUILD.txt ({0}) differs from Cinder\\BUILD.txt ({1}).", found, expected);
                return false;
            }
            message = UiLang.Format("正常（{0} 个 .dxil，无外部标记）", "OK ({0} .dxil files, no foreign markers)", dxilCount);
            return true;
        }

        static bool IsProcessRunning(string name)
        {
            try
            {
                Process[] list = Process.GetProcessesByName(name);
                bool any = list.Length > 0;
                for (int i = 0; i < list.Length; i++) list[i].Dispose();
                return any;
            }
            catch { return false; }
        }

        static bool TryReadHvciEnabled(out bool enabled)
        {
            enabled = false;
            try
            {
                using (RegistryKey key = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity"))
                {
                    if (key == null) return false;
                    object val = key.GetValue("Enabled");
                    if (val == null) return false;
                    enabled = Convert.ToInt32(val, CultureInfo.InvariantCulture) != 0;
                    return true;
                }
            }
            catch { return false; }
        }

        static bool CheckRebarHint(out string status)
        {
            try
            {
                using (RegistryKey cls = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"))
                {
                    if (cls != null)
                    {
                        foreach (string subName in cls.GetSubKeyNames())
                        {
                            if (!Regex.IsMatch(subName, @"^\d{4}$")) continue;
                            using (RegistryKey sub = cls.OpenSubKey(subName))
                            {
                                if (sub == null) continue;
                                object rebar = sub.GetValue("KMD_RebarEnabled");
                                if (rebar != null)
                                {
                                    bool on = Convert.ToInt32(rebar, CultureInfo.InvariantCulture) != 0;
                                    status = on ? UiLang.Tr("注册表显示已启用（KMD_RebarEnabled=1）") : UiLang.Tr("注册表显示未启用，建议在 BIOS 与驱动中开启 SAM / ReBAR");
                                    return on;
                                }
                            }
                        }
                    }
                }
            }
            catch { }
            status = UiLang.Tr("无法从注册表直接确认，请在 BIOS 及 AMD Adrenalin / NVIDIA 控制面板中确认 SAM / ReBAR 已开启。");
            return false;
        }

        void OpenLatestPlayLog()
        {
            string logPath = Path.Combine(CinderRoot, "logs", "play.log");
            if (!File.Exists(logPath))
                throw new FileNotFoundException(UiLang.T("尚未找到日志文件：", "Log file not found yet: ") + logPath);
            ShowLogViewerDialog(logPath);
        }

        void ShowLogViewerDialog(string logPath)
        {
            using (var dlg = new Form())
            {
                dlg.Text = UiLang.Tr("日志查看器（已剥离 ANSI 转义）") + " - " + Path.GetFileName(logPath);
                if (appIcon != null) { dlg.Icon = appIcon; dlg.ShowIcon = true; }
                dlg.ClientSize = new Size(920, 620);
                dlg.MinimumSize = new Size(882 + dlg.Width - dlg.ClientSize.Width, 420);
                dlg.StartPosition = FormStartPosition.CenterParent;
                dlg.BackColor = Theme.BgCanvas;
                dlg.ForeColor = Theme.InkPrimary;
                dlg.Font = Font;
                dlg.HandleCreated += delegate
                {
                    NativeMethods.ApplyDarkTitleBar(dlg.Handle);
                    NativeMethods.ApplyWindowIcons(dlg.Handle, appSmallIcon, appIcon);
                };

                var topBar = new Panel { Dock = DockStyle.Top, Height = 44, BackColor = Theme.BgSurface };
                var searchBox = new TextBox { Left = 12, Top = 10, Width = 280, BackColor = Theme.BgField, ForeColor = Theme.InkPrimary, BorderStyle = BorderStyle.FixedSingle };
                var prevBtn = new DarkButton { Text = UiLang.Tr("上一个"), Left = 300, Top = 8, Width = 72, Height = 28, Tone = ButtonTone.Secondary };
                var nextBtn = new DarkButton { Text = UiLang.Tr("下一个"), Left = 378, Top = 8, Width = 72, Height = 28, Tone = ButtonTone.Secondary };
                var matchLbl = new Label { Left = 458, Top = 12, Width = 120, Height = 20, ForeColor = Theme.InkSecondary, Font = fontSmall };
                var copyBtn = new DarkButton { Text = UiLang.Tr("复制纯文本"), Left = 588, Top = 8, Width = 104, Height = 28, Tone = ButtonTone.Secondary };
                var refreshBtn = new DarkButton { Text = UiLang.Tr("刷新"), Left = 698, Top = 8, Width = 68, Height = 28, Tone = ButtonTone.Secondary };
                var extBtn = new DarkButton { Text = UiLang.Tr("外部打开"), Left = 772, Top = 8, Width = 92, Height = 28, Tone = ButtonTone.Secondary };
                topBar.Controls.AddRange(new Control[] { searchBox, prevBtn, nextBtn, matchLbl, copyBtn, refreshBtn, extBtn });

                using (var monoFont = new Font("Consolas", 9.0F))
                {
                    var textBox = new TextBox
                    {
                        Dock = DockStyle.Fill,
                        Multiline = true,
                        ReadOnly = true,
                        ScrollBars = ScrollBars.Both,
                        WordWrap = false,
                        BackColor = Theme.BgField,
                        ForeColor = Theme.InkPrimary,
                        Font = monoFont
                    };

                    var matches = new List<int>();
                    int matchIdx = -1;
                    string plainText = "";

                    Action loadLog = delegate
                    {
                        try { plainText = StripAnsi(File.ReadAllText(logPath, Encoding.UTF8)); }
                        catch (Exception ex) { plainText = ex.Message; }
                        textBox.Text = plainText;
                        textBox.SelectionStart = textBox.TextLength;
                        textBox.ScrollToCaret();
                    };
                    Action<bool> findStep = delegate(bool forward)
                    {
                        string q = searchBox.Text;
                        matches.Clear();
                        if (!string.IsNullOrEmpty(q))
                        {
                            int pos = 0;
                            while ((pos = plainText.IndexOf(q, pos, StringComparison.OrdinalIgnoreCase)) >= 0)
                            {
                                matches.Add(pos);
                                pos += Math.Max(1, q.Length);
                            }
                        }
                        if (matches.Count == 0)
                        {
                            matchIdx = -1;
                            matchLbl.Text = string.IsNullOrEmpty(q) ? "" : UiLang.Tr("0 处匹配");
                            return;
                        }
                        if (forward) matchIdx = (matchIdx + 1) % matches.Count;
                        else matchIdx = (matchIdx <= 0 ? matches.Count - 1 : matchIdx - 1);
                        int at = matches[matchIdx];
                        textBox.HideSelection = false;
                        textBox.Select(at, q.Length);
                        textBox.ScrollToCaret();
                        matchLbl.Text = (matchIdx + 1).ToString(CultureInfo.InvariantCulture) + " / " + matches.Count.ToString(CultureInfo.InvariantCulture);
                    };

                    searchBox.TextChanged += delegate { matchIdx = -1; findStep(true); };
                    searchBox.KeyDown += delegate(object s, KeyEventArgs e)
                    {
                        if (e.KeyCode == Keys.Enter) { e.SuppressKeyPress = true; findStep(!e.Shift); }
                    };
                    prevBtn.Click += delegate { findStep(false); };
                    nextBtn.Click += delegate { findStep(true); };
                    copyBtn.Click += delegate
                    {
                        string toCopy = textBox.SelectionLength > 0 ? StripAnsi(textBox.SelectedText) : plainText;
                        try { Clipboard.SetText(toCopy); ShowStatus(UiLang.Tr("已复制剥离 ANSI 后的纯文本日志。"), Theme.Accent); } catch { }
                    };
                    refreshBtn.Click += delegate { loadLog(); matchIdx = -1; findStep(true); };
                    extBtn.Click += delegate
                    {
                        try { using (Process.Start(new ProcessStartInfo { FileName = logPath, UseShellExecute = true })) { } } catch { }
                    };

                    dlg.Controls.Add(textBox);
                    dlg.Controls.Add(topBar);
                    loadLog();
                    dlg.ShowDialog(this);
                }
            }
        }

        void ShowBenchmarkDialog(Form owner)
        {
            using (var dlg = CreateBenchmarkDialog())
            {
                FitReview(dlg, Screen.FromControl(this).WorkingArea);
                dlg.ShowDialog(owner);
            }
        }

        Form CreateBenchmarkDialog()
        {
            string directory = Path.Combine(CinderRoot, "runs", "benchmarks");
            string script = Path.Combine(CinderRoot, "tools", "Benchmark.ps1");
            string latest = Path.Combine(directory, "latest.txt");
            var dlg = new Form();
            try
            {
                dlg.Text = UiLang.Tr("基准测试");
                dlg.ClientSize = new Size(740, 444);
                dlg.StartPosition = FormStartPosition.CenterParent;
                dlg.FormBorderStyle = FormBorderStyle.FixedDialog;
                dlg.MinimizeBox = dlg.MaximizeBox = false;
                dlg.BackColor = Theme.BgCanvas;
                dlg.ForeColor = Theme.InkPrimary;
                dlg.Font = Font;
                if (appIcon != null) dlg.Icon = appIcon;
                dlg.HandleCreated += delegate { NativeMethods.ApplyDarkTitleBar(dlg.Handle); };
                var card = Card(dlg, 18, 16, 704, 216);
                var build = new DarkComboBox();
                var phase = new DarkComboBox();
                var scene = new DarkComboBox();
                BuildStackedCombo(card, UiLang.T("运行版本", "Runtime"), 16, 14, 210, build,
                    UiLang.Choices("新版", "旧版对照", "Fat LTO"));
                BuildStackedCombo(card, UiLang.T("测试缓存", "Test cache"), 240, 14, 180, phase,
                    UiLang.Choices("冷缓存", "热缓存"));
                BuildStackedCombo(card, UiLang.T("场景", "Scene"), 434, 14, 252, scene,
                    UiLang.Choices("城市驾驶", "夜间灯光", "宽屏 HUD", "VIrage Reference"));
                build.SelectedIndex = phase.SelectedIndex = scene.SelectedIndex = 0;
                LabelAt(card, UiLang.T("每个版本先冷后热。使用已保存设置和独立存档、缓存与日志。测试时请勿改动设置。",
                    "Run cold then warm for each version. Saved settings are copied. Saves, caches and logs are separate. Keep settings unchanged."),
                    16, 74, 670, 52, Theme.InkSecondary);
                var hint = LabelAt(card, "", 16, 126, 670, 80, Theme.InkPrimary);
                Action describe = delegate {
                    string[] guides = {
                        UiLang.T("手动驾驶 60 秒，保持相同路线、视角和车速。退出游戏后生成报告。", "Drive for 60 seconds with the same route, camera and speed. Exit to finish."),
                        UiLang.T("在同一夜景路口停留 60 秒，缓慢转动镜头，检查远处车灯与路灯。退出游戏后生成报告。", "Use the same intersection at night. Pan slowly for 60 seconds and inspect distant lights. Exit to finish."),
                        UiLang.T("先保存宽屏分辨率。观察小地图、字幕和暂停菜单，返回场景 60 秒后退出。", "Save a wide resolution first. Inspect the map, subtitles and pause menu, then play for 60 seconds and exit."),
                        UiLang.T("仅 Series X。需手动提供已锁定的 VIrage 压缩包，结果由外部工具生成。", "Series X only. Requires the pinned local VIrage archive. The external tool provides its own report.")
                    };
                    if (scene.SelectedIndex >= 0) hint.Text = guides[scene.SelectedIndex];
                };
                scene.SelectedIndexChanged += delegate { describe(); };
                describe();
                var results = Card(dlg, 18, 244, 704, 124);
                LabelAt(results, UiLang.T("最近一次记录", "Latest result"), 16, 6, 670, 26, Theme.InkSecondary);
                var summary = LabelAt(results, "", 16, 32, 670, 86, Theme.InkPrimary);
                Action refresh = delegate {
                    summary.Text = File.Exists(latest) ? File.ReadAllText(latest) :
                        UiLang.T("暂无记录。完成后可在报告目录查看 JSON 和汇总 CSV。", "No results yet. JSON and CSV reports will be available after the run.");
                };
                RunAction(refresh);
                bool busy = false;
                dlg.FormClosing += delegate(object s, FormClosingEventArgs e) { if (busy && e.CloseReason == CloseReason.UserClosing) e.Cancel = true; };
                var open = ButtonAt(dlg, UiLang.T("打开报告目录", "Open results"), 18, 386, 168, 38, ButtonTone.Secondary, ButtonGlyph.None,
                    delegate { RunAction(delegate { Directory.CreateDirectory(directory); Process.Start("explorer.exe", "\"" + directory + "\""); }); }, false);
                var close = ButtonAt(dlg, "关闭", 602, 386, 120, 38, ButtonTone.Secondary, ButtonGlyph.None, delegate { dlg.Close(); }, false);
                DarkButton run = null;
                run = ButtonAt(dlg, UiLang.T("开始测试", "Run benchmark"), 408, 386, 180, 38, ButtonTone.Primary, ButtonGlyph.None, async delegate
                {
                    if (busy) return;
                    if (runningProcess != null || dependencyCheckInFlight || dependencyDownloadInFlight || IsProcessRunning("cinder"))
                    { summary.Text = UiLang.T("请先退出游戏并等待依赖检查完成。", "Close the game and wait for dependency checks."); return; }
                    if (hasUnsavedChanges || !File.Exists(GameDirFile) || FindMissingExternalDlls().Count != 0)
                    { summary.Text = UiLang.T("请先补齐依赖、选择游戏目录并保存设置。", "Install missing dependencies, choose a game folder and save settings first."); return; }
                    if (scene.SelectedIndex == 3 && !File.Exists(Path.Combine(CinderRoot, "tools", "virage-v0.7.3.post1-win-x64.zip")))
                    { summary.Text = UiLang.T("未找到可选文件 Cinder\\tools\\virage-v0.7.3.post1-win-x64.zip。内置场景无需此工具。", "Missing optional Cinder\\tools\\virage-v0.7.3.post1-win-x64.zip. Built-in scenes do not need it."); return; }
                    var names = new[] { "drive", "lights", "hud", "virage-reference" };
                    string args = "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"" + script + "\" -Build " +
                        (new[] { "candidate", "control", "fat" })[build.SelectedIndex] + " -Phase " +
                        (phase.SelectedIndex == 0 ? "cold" : "warm") + " -Scene " + names[scene.SelectedIndex] +
                        (mode.SelectedIndex == 0 ? " -SeriesS" : "");
                    string shell = Path.Combine(Environment.SystemDirectory, "WindowsPowerShell", "v1.0", "powershell.exe");
                    busy = true;
                    run.Enabled = close.Enabled = open.Enabled = build.Enabled = phase.Enabled = scene.Enabled = false;
                    summary.Text = UiLang.T("正在测试。请正常退出游戏，等待报告生成。", "Running. Exit the game normally and wait for the report.");
                    try
                    {
                        await Task.Run(delegate {
                            using (var child = Process.Start(new ProcessStartInfo(shell, args) {
                                WorkingDirectory = CinderRoot, UseShellExecute = false, CreateNoWindow = true, RedirectStandardError = true
                            }))
                            {
                                string error = child.StandardError.ReadToEnd();
                                child.WaitForExit();
                                if (child.ExitCode != 0) throw new InvalidOperationException(error.Length == 0 ? "Exit " + child.ExitCode : error.Trim());
                            }
                        });
                        if (!dlg.IsDisposed) refresh();
                    }
                    catch (Exception ex)
                    {
                        if (!dlg.IsDisposed)
                        {
                            summary.Text = UiLang.T("测试未完成。热缓存需要相同版本、场景和配置的有效冷缓存记录。", "Run incomplete. Warm runs require a valid matching cold run.");
                            MessageBox.Show(dlg, ex.Message, dlg.Text, MessageBoxButtons.OK, MessageBoxIcon.Warning);
                        }
                    }
                    finally
                    {
                        busy = false;
                        if (!dlg.IsDisposed) run.Enabled = close.Enabled = open.Enabled = build.Enabled = phase.Enabled = scene.Enabled = true;
                    }
                }, false);
                return dlg;
            }
            catch { dlg.Dispose(); throw; }
        }

        void ShowSystemHealthDialog()
        {
            using (var dlg = new Form())
            {
                dlg.Text = UiLang.Tr("系统体检 · 运行环境检查");
                if (appIcon != null) { dlg.Icon = appIcon; dlg.ShowIcon = true; }
                dlg.ClientSize = new Size(760, 590);
                dlg.FormBorderStyle = FormBorderStyle.FixedDialog;
                dlg.MaximizeBox = false;
                dlg.MinimizeBox = false;
                dlg.StartPosition = FormStartPosition.CenterParent;
                dlg.BackColor = Theme.BgCanvas;
                dlg.ForeColor = Theme.InkPrimary;
                dlg.Font = Font;
                dlg.HandleCreated += delegate
                {
                    NativeMethods.ApplyDarkTitleBar(dlg.Handle);
                    NativeMethods.ApplyWindowIcons(dlg.Handle, appSmallIcon, appIcon);
                };

                CardPanel card = Card(dlg, 18, 16, 724, 510);
                Label head = LabelAt(card, "以下检查基于纯 Win32 API 与注册表（不依赖 WMI / System.Management）", 18, 12, 688, 22, Theme.InkSecondary);
                head.Font = fontSmall;

                var list = new List<string[]>();

                // 1. VBS / HVCI
                bool hvciOn;
                if (TryReadHvciEnabled(out hvciOn))
                    list.Add(new[] { hvciOn ? "WARN" : "OK", UiLang.Tr("VBS / HVCI 内存完整性"), hvciOn ? UiLang.Tr("已开启（可能带来轻微 CPU/帧率开销）") : UiLang.Tr("已关闭") });
                else
                    list.Add(new[] { "INFO", UiLang.Tr("VBS / HVCI 内存完整性"), UiLang.Tr("未能读取注册表状态") });

                // 2. Active Power Plan
                Guid planGuid;
                Guid powerSaver = new Guid("a1841308-3541-4fab-bc81-f71556f20b4a");
                if (NativeMethods.TryGetActivePowerPlanGuid(out planGuid))
                {
                    bool isSaver = planGuid == powerSaver;
                    list.Add(new[] { isSaver ? "WARN" : "OK", UiLang.Tr("电源计划"), isSaver ? UiLang.Tr("当前为「节能模式」，建议切到平衡或高性能") : UiLang.T("正常（GUID：", "OK (GUID: ") + planGuid.ToString() + ")" });
                }
                else
                    list.Add(new[] { "INFO", UiLang.Tr("电源计划"), UiLang.Tr("未能查询活动电源方案") });

                // 3. Pagefile / Commit headroom
                double usedPhys, totalPhys, usedCommit, totalCommit;
                if (HardwareInfo.DetectMemoryStatus(out usedPhys, out totalPhys, out usedCommit, out totalCommit) && totalCommit > 0)
                {
                    double freeGb = totalCommit > usedCommit ? (totalCommit - usedCommit) : 0.0;
                    double totalGb = totalCommit;
                    bool low = freeGb < 12.0;
                    list.Add(new[] { low ? "WARN" : "OK", UiLang.Tr("分页文件与提交余量"), UiLang.Format("剩余 {0:0.0} / {1:0.0} GiB{2}", "Free {0:0.0} / {1:0.0} GiB{2}", freeGb, totalGb, low ? UiLang.Tr("（建议增大系统分页文件）") : "") });
                }
                else
                    list.Add(new[] { "INFO", UiLang.Tr("分页文件与提交余量"), UiLang.Tr("未能读取 GlobalMemoryStatusEx") });

                // 4. ReBAR hint
                string rebarMsg;
                bool rebarOk = CheckRebarHint(out rebarMsg);
                list.Add(new[] { rebarOk ? "OK" : "INFO", UiLang.Tr("Resizable BAR / SAM"), rebarMsg });

                // 5. RTSS + DLSS FG
                string fg = GetSettingValue("frame_generation").ToLowerInvariant();
                string fgGen = GetSettingValue("frame_generator").ToLowerInvariant();
                bool fgOn = fg == "2x" || fg == "3x" || fg == "4x" || fg == "5x" || fg == "6x";
                bool rtss = IsProcessRunning("RTSS");
                bool rtssRisk = rtss && fgOn && (fgGen == "dlss" || (!isRadeon && fgGen == "default"));
                list.Add(new[] { rtssRisk ? "WARN" : "OK", UiLang.Tr("RTSS 与 DLSS FG 冲突"), rtssRisk ? UiLang.Tr("检测到 RTSS.exe 与 DLSS FG 并行，建议关闭或设检测级别 None") : (rtss ? UiLang.Tr("RTSS 运行中（当前未开启 DLSS FG）") : UiLang.Tr("未检测到 RTSS 冲突")) });

                // 6. 8 External DLLs & Win10 D3D12Core.dll
                List<string> missing = FindMissingExternalDlls();
                bool win10 = IsWindows10OrOlder();
                if (missing.Count == 0)
                    list.Add(new[] { "OK", UiLang.Tr("8 个外置依赖 DLL"), UiLang.Tr("已全部就位（闭源 DLL 保持外置分离）") });
                else
                    list.Add(new[] { "WARN", UiLang.Tr("8 个外置依赖 DLL"), UiLang.Format("{0}缺少 {1} 个：{2}", "{0}Missing {1}: {2}", win10 ? UiLang.Tr("[Win10] ") : "", missing.Count, string.Join(", ", missing.ToArray())) });

                // 7. Shader-replace pack check
                string srMsg;
                bool srOk = CheckShaderReplaceStatus(out srMsg);
                list.Add(new[] { srOk ? "OK" : "WARN", UiLang.Tr("着色器替换包校验"), srMsg });

                int y = 42;
                for (int i = 0; i < list.Count; i++)
                {
                    string st = list[i][0];
                    Color col = st == "OK" ? Theme.Accent : (st == "WARN" ? Theme.WarnText : Theme.InfoText);
                    var row = new Panel { Bounds = new Rectangle(16, y, 692, 58), BackColor = Theme.BgField };
                    Label badge = LabelAt(row, st, 10, 17, 48, 22, col);
                    badge.Font = fontMicro;
                    Label nameLbl = LabelAt(row, list[i][1], 62, 6, 616, 22, Theme.InkPrimary);
                    nameLbl.Font = fontBold;
                    Label detailLbl = LabelAt(row, list[i][2], 62, 30, 616, 22, Theme.InkSecondary);
                    detailLbl.Font = fontSmall;
                    detailLbl.AutoEllipsis = true;
                    hints.SetToolTip(detailLbl, list[i][2]);
                    card.Controls.Add(row);
                    y += 62;
                }

                if (missing.Count > 0)
                {
                    DarkButton fixBtn = ButtonAt(dlg, "运行 Setup-Dependencies.ps1 -Download", 18, 540, 290, 34, ButtonTone.Primary, ButtonGlyph.None, delegate { RunSetupDependenciesDownload(); }, false);
                    hints.SetToolTip(fixBtn, UiLang.Tr("调用根目录 Setup-Dependencies.ps1 -Download 下载并校验外置 DLL。"));
                }
                ButtonAt(dlg, "基准测试", 330, 540, 164, 34, ButtonTone.Secondary, ButtonGlyph.None, delegate { ShowBenchmarkDialog(dlg); }, false);
                ButtonAt(dlg, "关闭", 642, 540, 100, 34, ButtonTone.Secondary, ButtonGlyph.None, delegate { dlg.Close(); }, false);
                FitReview(dlg, Screen.FromControl(this).WorkingArea);
                dlg.ShowDialog(this);
            }
        }

        string RunCinderSubcommand(string subArgs, out int exitCode)
        {
            string cinderExe = Path.Combine(CinderRoot, "bin", "cinder.exe");
            if (!File.Exists(cinderExe))
                throw new FileNotFoundException(UiLang.T("找不到运行程序：", "Runtime executable not found: ") + cinderExe);

            var psi = new ProcessStartInfo(cinderExe, subArgs)
            {
                WorkingDirectory = CinderRoot,
                UseShellExecute = false,
                CreateNoWindow = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8,
                StandardErrorEncoding = Encoding.UTF8
            };
            psi.EnvironmentVariables["CINDER_DATA_DIR"] = Path.Combine(CinderRoot, "data");
            psi.EnvironmentVariables["CINDER_CACHE_DIR"] = Path.Combine(CinderRoot, "cache");

            return RunToolProcess(psi, subArgs.StartsWith("saves --verify --backup ", StringComparison.Ordinal) ? 180000 : 15000, out exitCode);
        }

        static string RunToolProcess(ProcessStartInfo psi, int timeoutMs, out int exitCode)
        {
            string stdout, stderr;
            Stopwatch sw = Stopwatch.StartNew();
            using (Process proc = Process.Start(psi))
            {
                Task<string> output = proc.StandardOutput.ReadToEndAsync();
                Task<string> error = proc.StandardError.ReadToEndAsync();
                Func<int> remaining = () => Math.Max(0, timeoutMs - (int)sw.ElapsedMilliseconds);
                if (!proc.WaitForExit(remaining()) || !output.Wait(remaining()) || !error.Wait(remaining()))
                {
                    try { proc.Kill(); } catch { }
                    throw new TimeoutException(UiLang.Format("执行 cinder.exe 超时（{0} 秒）。", "cinder.exe timed out after {0} seconds.", timeoutMs / 1000));
                }
                exitCode = proc.ExitCode;
                stdout = output.Result.TrimEnd();
                stderr = error.Result.TrimEnd();
            }
            if (stdout.Length > 0 && stderr.Length > 0)
                return (stdout + Environment.NewLine + stderr).Trim();
            return (stdout.Length > 0 ? stdout : stderr).Trim();
        }

        void RunZipLogs()
        {
            string logsDir = Path.Combine(CinderRoot, "logs");
            Directory.CreateDirectory(logsDir);

            var beforeZips = new Dictionary<string, DateTime>(StringComparer.OrdinalIgnoreCase);
            foreach (FileInfo f in new DirectoryInfo(logsDir).GetFiles("*.zip"))
                beforeZips[f.FullName] = f.LastWriteTimeUtc;

            int code;
            string outText = RunCinderSubcommand("zip-logs", out code);
            if (code != 0)
                throw new InvalidOperationException(UiLang.Format("打包日志失败 (退出码 {0})：", "Failed to zip logs (exit {0}): ", code) + outText);

            string latestZip = null;
            Match zipMatch = Regex.Match(outText, @"([^\r\n""'<>|]+\.zip)", RegexOptions.IgnoreCase);
            if (zipMatch.Success)
            {
                string rawZip = zipMatch.Groups[1].Value.Trim();
                string candidate = Path.IsPathRooted(rawZip) ? rawZip : Path.Combine(CinderRoot, rawZip);
                try
                {
                    string fullCandidate = Path.GetFullPath(candidate);
                    if (File.Exists(fullCandidate))
                    {
                        DateTime curTime = File.GetLastWriteTimeUtc(fullCandidate);
                        DateTime prevTime;
                        if (!beforeZips.TryGetValue(fullCandidate, out prevTime) || curTime > prevTime)
                            latestZip = fullCandidate;
                    }
                }
                catch { }
            }

            if (string.IsNullOrEmpty(latestZip))
            {
                latestZip = new DirectoryInfo(logsDir)
                    .GetFiles("*.zip")
                    .Where(f =>
                    {
                        DateTime prev;
                        return !beforeZips.TryGetValue(f.FullName, out prev) || f.LastWriteTimeUtc > prev;
                    })
                    .OrderByDescending(f => f.LastWriteTimeUtc)
                    .Select(f => f.FullName)
                    .FirstOrDefault();
            }

            if (!string.IsNullOrEmpty(latestZip))
            {
                using (Process.Start("explorer.exe", "/select,\"" + latestZip + "\"")) { }
                ShowStatus(UiLang.T("已生成诊断日志包：", "Diagnostic log archive created: ") + Path.GetFileName(latestZip), Theme.Accent);
            }
            else
            {
                OpenFolder(logsDir);
                ShowStatus(UiLang.Tr("日志打包完成（请查看 logs 目录）。"), Theme.Accent);
            }
        }

        static string QuoteWindowsArg(string arg)
        {
            if (string.IsNullOrEmpty(arg)) return "\"\"";
            var sb = new StringBuilder();
            sb.Append('"');
            int backslashes = 0;
            for (int i = 0; i < arg.Length; i++)
            {
                char ch = arg[i];
                if (ch == '\\')
                {
                    backslashes++;
                }
                else if (ch == '"')
                {
                    sb.Append('\\', backslashes * 2 + 1);
                    sb.Append('"');
                    backslashes = 0;
                }
                else
                {
                    if (backslashes > 0)
                    {
                        sb.Append('\\', backslashes);
                        backslashes = 0;
                    }
                    sb.Append(ch);
                }
            }
            if (backslashes > 0) sb.Append('\\', backslashes * 2);
            sb.Append('"');
            return sb.ToString();
        }

        // Only values actually emitted by recommend.rs and supported by this UI.
        // Do not import FG, personal preferences, arbitrary keys or malformed budgets.
        internal static List<KeyValuePair<string, string>> CommunityProposals(string report)
        {
            var choices = new List<KeyValuePair<string, string>>();
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (string line in (report ?? "").Split(new[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries))
            {
                Match m = Regex.Match(line, @"^  ([a-z0-9_]+)\s*:\s*.*?\s*->\s*(.+?)\s*$");
                if (!m.Success) continue;
                string key = F10SettingsCatalog.NormalizeSettingKey(m.Groups[1].Value);
                string value = m.Groups[2].Value.Trim().ToLowerInvariant();
                if (key == "console")
                {
                    if (value != "series-s" && value != "series-x") continue;
                }
                else if (key == "stream_budget" || key == "card_budget")
                {
                    if (!IsValidOptionValue(key, value)) continue;
                }
                else
                {
                    if (key != "resolution" && key != "upscaler_mode" && key != "texture_detail"
                        && key != "global_illumination_quality") continue;
                    var def = F10SettingsCatalog.PictureSettings.Concat(F10SettingsCatalog.UntestedSettings)
                        .FirstOrDefault(d => d.Key == key);
                    if (def == null || !def.Choices.Any(c => c.Value == value)) continue;
                }
                if (seen.Add(key)) choices.Add(new KeyValuePair<string, string>(key, value));
            }
            return choices;
        }

        void ShowHardwareRecommendDialog()
        {
            string folder = TryValidFolder(game.Text, LauncherDirectory) ?? TryValidFolder(ReadConfiguredGameFolder(), CinderRoot);
            string cmdArgs = !string.IsNullOrEmpty(folder) ? ("recommend " + QuoteWindowsArg(folder)) : "recommend";
            int code;
            string report = RunCinderSubcommand(cmdArgs, out code);
            if (code != 0 && string.IsNullOrWhiteSpace(report))
                throw new InvalidOperationException(UiLang.Format("硬件推荐检测失败，退出码 {0}", "Hardware recommendation check failed (exit {0})", code));

            ShowHardwareReport(report, code);
        }

        HardwareProfile CurrentHardwareProfile()
        {
            if (hardwareProfileOverride != null) return hardwareProfileOverride;
            StartupHardware hw = hardware.Result;
            HardwareProfile baseProf = hw.Profile;
            string gpu = !string.IsNullOrEmpty(detectedGpuName) ? detectedGpuName : (baseProf != null ? baseProf.GpuName : hw.Gpu);
            int vram = detectedVramGb > 0 ? detectedVramGb : (baseProf != null ? baseProf.VramGb : hw.Vram);
            if (baseProf != null && string.Equals(baseProf.GpuName, gpu, StringComparison.Ordinal) && baseProf.VramGb == vram)
                return baseProf;
            Size disp = baseProf != null ? new Size(baseProf.DisplayWidth, baseProf.DisplayHeight) : HardwareInfo.PrimaryDisplayPixels();
            return HardwareInfo.BuildHardwareProfile(
                baseProf != null ? baseProf.CpuName : hw.Cpu,
                baseProf != null ? baseProf.CpuVendor : "",
                baseProf != null ? baseProf.PhysicalCores : Math.Max(1, hw.Threads / 2),
                baseProf != null ? baseProf.LogicalThreads : hw.Threads,
                baseProf != null && baseProf.IsHybridCpu,
                baseProf != null ? baseProf.PCores : 0,
                baseProf != null ? baseProf.ECores : 0,
                baseProf != null ? baseProf.RamGb : hw.Ram,
                gpu, vram, disp.Width, disp.Height);
        }

        bool EvaluateHardwareAutoAdapt(HardwareProfile profile, Dictionary<string, string> diskOpt, bool initialLoad)
        {
            hardwareAdaptNotice = "";
            formatHardwareNotice = null;
            lastHardwareAdaptSummary = "";
            if (!hardwareAutoAdapt.Checked || profile == null || !profile.HasValidHardware) return false;
            evaluatedHardwareFingerprint = profile.Fingerprint;
            string savedFp = GetRememberedValue("hardware_fingerprint") ?? "";
            if (string.Equals(savedFp, profile.Fingerprint, StringComparison.Ordinal)) return false;

            HardwareAdaptivePlan plan = HardwareAdaptiveAdvisor.BuildPlan(profile, HasXeRuntime(), HasXeSrRuntime());
            var current = ReadOptionControls();
            bool hardwareChanged = savedFp.Length > 0;
            var toApply = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);

            foreach (var kv in plan.Options)
            {
                string curVal;
                if (!current.TryGetValue(kv.Key, out curVal)) curVal = "";
                if (string.Equals(curVal, kv.Value, StringComparison.OrdinalIgnoreCase)) continue;

                // A first run has no provenance for explicit values, even factory defaults.
                if (!hardwareChanged && diskOpt != null && diskOpt.ContainsKey(kv.Key)) continue;
                toApply[kv.Key] = kv.Value;
            }

            bool changeMode = false;
            int targetModeIdx = mode.SelectedIndex;
            if (plan.ConsoleMode != null)
            {
                int desired = plan.ConsoleMode == "x" ? 1 : 0;
                if (desired != mode.SelectedIndex && (hardwareChanged || string.IsNullOrEmpty(GetRememberedValue("mode"))))
                {
                    changeMode = true;
                    targetModeIdx = desired;
                }
            }

            if (toApply.Count == 0 && !changeMode)
            {
                lastHardwareAdaptSummary = profile.ShortSummary();
                return false;
            }

            bool prevLoading = loading;
            loading = true;
            try
            {
                if (changeMode) mode.SelectedIndex = targetModeIdx;
                if (toApply.Count > 0) ApplyOptionValues(toApply, true);
            }
            finally { loading = prevLoading; }

            int changedCount = toApply.Count + (changeMode ? 1 : 0);
            lastHardwareAdaptSummary = profile.ShortSummary();
            MarkUnsaved();
            if (hardwareChanged)
            {
                formatHardwareNotice = () => UiLang.Format(
                    "检测到硬件变更（{0}）：已自动适配 {1} 项安全运行参数，保留手动画质偏好（保存或启动后写入）。",
                    "Hardware change detected ({0}): auto-adapted {1} safe runtime option(s), preserving manual picture settings (save or launch to write).",
                    profile.ShortSummary(), changedCount);
            }
            else
            {
                formatHardwareNotice = () => UiLang.Format(
                    "硬件自适应已就绪（{0}）：已匹配 {1} 项安全运行参数，点击「硬件建议」可预览详情。",
                    "Hardware auto-adapt ready ({0}): matched {1} safe runtime option(s). Click HW Advice to preview.",
                    profile.ShortSummary(), changedCount);
            }
            hardwareAdaptNotice = formatHardwareNotice();
            if (!initialLoad)
            {
                UpdateSummaryBadges();
                UpdateLivePipelinePreview();
                lastTipAdvText = "";
                RefreshHardwareTelemetry();
            }
            return true;
        }

        void ShowHardwareReport(string report, int code)
        {
            var profile = CurrentHardwareProfile();
            var plan = HardwareAdaptiveAdvisor.BuildPlan(profile, HasXeRuntime(), HasXeSrRuntime());
            var local = F10SettingsCatalog.BuildRenderPreset(plan.RecommendedPresetId);
            var proposals = CommunityProposals(code == 0 ? report : "");
            if (profile.IsUma || profile.Tier != LowSpecTier.None)
                proposals.RemoveAll(p => p.Key == "frame_generation" && p.Value != "off");
            string resolution = proposals.FirstOrDefault(kv => kv.Key == "resolution").Value;
            report = string.Join(Environment.NewLine, (report ?? "").Split(new[] { "\r\n", "\n" }, StringSplitOptions.None)
                .Where(l => !l.Contains("series-s.cmd") && !l.Contains("cinder recommend --apply")));
            using (var dlg = ReviewDialog(UiLang.Tr("硬件建议 · 选用后只更新界面"), 768, 560))
            {
                dlg.Name = "HardwareReview";
                var card = Card(dlg, 16, 14, 736, 230);
                LabelAt(card, UiLang.T("推荐画质  ·  ", "Suggested preset  ·  ") + local.Title + "   /   " + local.Summary,
                    16, 10, 706, 25, Theme.InkPrimary).Font = fontHeading;
                string hwOverview = UiLang.Format("硬件识别：{0}", "Detected: {0}", profile.ShortSummary())
                    + "   ·   " + (hardwareAutoAdapt.Checked ? UiLang.T("硬件自适应：开", "HW Auto-Adapt: On") : UiLang.T("硬件自适应：关", "HW Auto-Adapt: Off"));
                LabelAt(card, hwOverview, 16, 37, 706, 22, Theme.Accent).Font = fontSmall;
                LabelAt(card, HardwareBasis(), 16, 61, 706, 44, Theme.InkSecondary);
                long output, render;
                string display = RenderEstimate(out output, out render);
                int recent = GraphicsAdvice.RecentBudget(Path.Combine(CinderRoot, "logs", "play.log"), profile.GpuName);
                if (recent > 0) display += UiLang.T("  ·  旧日志最低预算 ", "  ·  Previous log minimum ") + recent + " MiB";
                LabelAt(card, display, 16, 107, 706, 22, Theme.InfoText).Font = fontSmall;
                AddDivider(card, 16, 134, 704);
                string reasonText = string.Join(Environment.NewLine, plan.Reasons.Take(4));
                LabelAt(card, reasonText, 16, 141, 706, 82, Theme.InkSecondary).Font = fontSmall;
                LabelAt(dlg, UiLang.T("社区建议 · 可改运行模式、预算、超分模式和画质，保留帧生成", "Community · May change mode, budgets, upscale mode and quality. Keeps FG."),
                    18, 252, 730, 26, Theme.InkPrimary).Font = fontBold;
                var box = new TextBox { Multiline = true, ReadOnly = true, ScrollBars = ScrollBars.Vertical,
                    WordWrap = true, BorderStyle = BorderStyle.None, BackColor = Theme.BgField, ForeColor = Theme.InkPrimary,
                    Font = fontSmall, Text = string.IsNullOrEmpty(report) ? UiLang.T("(无输出)", "(No output)") : report,
                    Bounds = new Rectangle(18, 284, 732, 152) };
                dlg.Controls.Add(box);
                var include = new DarkToggle { Name = "IncludeResolution", Visible = resolution != null };
                CheckAt(dlg, include, UiLang.Format("仅社区导入时更改输出  {0}  →  {1}", "Include output in community import  {0}  →  {1}",
                    EffectiveResolution(), resolution), 18, 447, 730);
                if (resolution == null)
                    LabelAt(dlg, UiLang.T("社区导入保留当前输出。", "Community import keeps your output."), 18, 447, 730, 30, Theme.InkSecondary);
                ButtonAt(dlg, UiLang.T("预览 ", "Preview ") + local.Title, 18, 499, 174, 40,
                    ButtonTone.Primary, ButtonGlyph.None, delegate
                    {
                        if (ApplyRenderPreset(local.ResId, true)) dlg.DialogResult = DialogResult.OK;
                    }, false);
                var previewHw = ButtonAt(dlg, UiLang.T("预览硬件优化", "Preview HW Adapt"), 200, 499, 189, 40, ButtonTone.Secondary, ButtonGlyph.None, delegate
                {
                    if (ShowHardwareOptimizePreview()) dlg.DialogResult = DialogResult.OK;
                }, false);
                previewHw.Name = "PreviewHwOptimize";
                var import = ButtonAt(dlg, "", 397, 499, 228, 40, ButtonTone.Secondary, ButtonGlyph.None, delegate
                {
                    ApplyRecommendedProposals(proposals, include.Checked);
                    dlg.DialogResult = DialogResult.OK;
                }, false);
                import.Name = "ImportCommunity";
                Action refresh = delegate
                {
                    int count = proposals.Count(p => p.Key != "resolution" || include.Checked);
                    import.Enabled = code == 0 && count > 0;
                    import.Text = code != 0 ? UiLang.Format("检测失败 ({0})", "Detection failed ({0})", code)
                        : UiLang.Format("导入社区建议 ({0})", "Import community ({0})", count);
                };
                include.CheckedChanged += delegate { refresh(); };
                refresh();
                dlg.CancelButton = ButtonAt(dlg, "关闭", 633, 499, 117, 40, ButtonTone.Secondary, ButtonGlyph.None, dlg.Close, false);
                dlg.Shown += delegate { ((Control)dlg.CancelButton).Focus(); };
                ShowReview(dlg);
            }
        }

        void ApplyRecommendedProposals(List<KeyValuePair<string, string>> proposals, bool includeResolution = false)
        {
            if (proposals == null) return;
            var selected = proposals.Where(p => includeResolution || p.Key != "resolution").ToList();
            if (selected.Count == 0) return;
            SavePresetSnapshot();
            lastPresetSnapshot.ChangesMode = selected.Any(p => p.Key == "console");
            lastPresetSnapshot.PictureKeys = new HashSet<string>();
            bool prevLoading = loading;
            loading = true;
            try
            {
                // CommunityProposals already validated and normalized this allowlist.
                foreach (var kv in selected)
                {
                    if (kv.Key == "console") mode.SelectedIndex = kv.Value == "series-s" ? 0 : 1;
                    else if (kv.Key == "stream_budget" || kv.Key == "card_budget")
                    {
                        lastPresetSnapshot.OptionKeys.Add(kv.Key);
                        ApplyOptionValues(new Dictionary<string,string> { { kv.Key, kv.Value } }, true);
                    }
                    else
                    {
                        lastPresetSnapshot.PictureKeys.Add(kv.Key);
                        SetSettingComboValue(kv.Key, kv.Value);
                        SetSettingDirty(kv.Key);
                        UpdateSettingRowAppearance(kv.Key);
                    }
                }
            }
            finally { loading = prevLoading; }
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1] && pictureModifiedOnly != null && pictureModifiedOnly.Checked) ReflowPictureGroups();
            if (tabBuilt[2]) ApplyUntestedFilter();
            ShowStatus(UiLang.Format("已应用 {0} 项社区建议，保存前可撤销。", "Applied {0} community suggestion(s). Undo before saving.", selected.Count), Theme.Accent);
        }

        bool ShowHardwareOptimizePreview()
        {
            HardwareProfile profile = CurrentHardwareProfile();
            return PreviewHardwarePlan(HardwareAdaptiveAdvisor.BuildPlan(profile, HasXeRuntime(), HasXeSrRuntime()), null);
        }

        bool PreviewHardwarePlan(HardwareAdaptivePlan plan, string quickTitle)
        {
            HardwareProfile profile = plan.Profile;
            var curOpt = ReadOptionControls();

            var runtimeDiffs = new List<string>();
            if (plan.ConsoleMode != null)
            {
                string curMode = mode.SelectedIndex == 1 ? "series-x" : "series-s";
                string nextMode = plan.ConsoleMode == "x" ? "series-x" : "series-s";
                if (curMode != nextMode)
                    runtimeDiffs.Add("mode : " + curMode + "  →  " + nextMode);
            }
            foreach (var kv in plan.Options.OrderBy(p => p.Key, StringComparer.OrdinalIgnoreCase))
            {
                string before;
                if (!curOpt.TryGetValue(kv.Key, out before)) before = "";
                if (!string.Equals(before, kv.Value, StringComparison.OrdinalIgnoreCase))
                    runtimeDiffs.Add(kv.Key + " : " + before + "  →  " + kv.Value);
            }

            var pictureDiffs = new List<string>();
            foreach (var kv in PictureRuntimeChanges(plan, curOpt))
                pictureDiffs.Add(kv.Key + " : " + curOpt[kv.Key] + "  →  " + kv.Value);
            foreach (var kv in plan.RecommendedPicture.OrderBy(p => p.Key, StringComparer.OrdinalIgnoreCase))
            {
                string before = GetSettingValue(kv.Key);
                if (!string.Equals(before, kv.Value, StringComparison.OrdinalIgnoreCase))
                    pictureDiffs.Add(kv.Key + " : " + before + "  →  " + kv.Value);
            }

            using (var dlg = ReviewDialog(quickTitle ?? UiLang.T("按当前硬件自动优化 · 预览应用", "Hardware Auto-Optimize · Preview"), 740, 500))
            {
                dlg.Name = "HardwareAdaptReview";
                LabelAt(dlg, UiLang.Format("当前识别硬件：{0}", "Detected Hardware: {0}", profile.ShortSummary()),
                    20, 14, 700, 24, Theme.InkPrimary).Font = fontHeading;
                LabelAt(dlg, UiLang.T("脱敏指纹：", "Fingerprint: ") + profile.Fingerprint,
                    20, 40, 700, 20, Theme.InkMuted).Font = fontSmall;

                var details = new StringBuilder();
                details.AppendLine(UiLang.T("【自适应判定依据】", "[Hardware Adaptation Basis]"));
                foreach (string r in plan.Reasons) details.AppendLine("• " + r);
                details.AppendLine();
                details.AppendLine(UiLang.Format("【运行参数变更 ({0} 项)】", "[Runtime Option Changes ({0})]", runtimeDiffs.Count));
                if (runtimeDiffs.Count == 0)
                    details.AppendLine(UiLang.T("  当前运行参数已与本机硬件最佳配置一致。", "  Runtime options already match this hardware."));
                else
                    foreach (string d in runtimeDiffs) details.AppendLine("  " + d);

                if (pictureDiffs.Count > 0)
                {
                    details.AppendLine();
                    details.AppendLine(quickTitle != null ? UiLang.T("【帧率与帧生成（可取消）】", "[Frame cap and FG (optional)]") :
                        UiLang.Format("【可选画质/超分建议 ({0} 项，默认不改动)】", "[Optional Upscaling/Picture Advice ({0}, opt-in)]", pictureDiffs.Count));
                    foreach (string d in pictureDiffs) details.AppendLine("  " + d);
                }

                var previewBox = new TextBox
                {
                    Multiline = true, ReadOnly = true, ScrollBars = ScrollBars.Vertical, WordWrap = true,
                    BorderStyle = BorderStyle.None, BackColor = Theme.BgField, ForeColor = Theme.InkPrimary,
                    Font = fontSmall, Text = details.ToString(),
                    Bounds = new Rectangle(20, 68, 700, 316)
                };
                dlg.Controls.Add(previewBox);

                var includePic = new DarkToggle { Name = "IncludePictureAdvice", Checked = quickTitle != null && pictureDiffs.Count > 0, Visible = pictureDiffs.Count > 0 };
                CheckAt(dlg, includePic, quickTitle != null
                    ? UiLang.T("关闭帧生成，帧率上限设为 30 FPS（取消勾选可保留原值）", "Disable FG and cap at 30 FPS. Uncheck to keep current values.")
                    : UiLang.Format("同时应用可选超分/帧生成与管线建议（{0} 项，取消勾选则保留您手调的画质偏好）",
                    "Also apply optional upscaling/FG & pipeline suggestions ({0}; leave unchecked to preserve your picture tweaks)", pictureDiffs.Count),
                    20, 396, 700);
                if (pictureDiffs.Count == 0)
                    LabelAt(dlg, UiLang.T("仅调整硬件相关运行参数，不覆盖您的分辨率、超分、帧生成或画质偏好。",
                        "Adjusts hardware-coupled runtime options only; preserves resolution, upscaling, FG, and picture tweaks."), 20, 396, 700, 26, Theme.InkSecondary).Font = fontSmall;

                var applyBtn = ButtonAt(dlg, "", 530, 444, 190, 40, ButtonTone.Primary, ButtonGlyph.None, delegate
                {
                    ApplyHardwarePlan(plan, includePic.Checked);
                    dlg.DialogResult = DialogResult.OK;
                }, false);
                applyBtn.Name = "ApplyHardwareAdapt";

                Action refreshBtn = delegate
                {
                    int total = runtimeDiffs.Count + (includePic.Checked ? pictureDiffs.Count : 0);
                    applyBtn.Enabled = total > 0;
                    applyBtn.Text = total > 0
                        ? UiLang.Format("应用 {0} 项硬件优化", "Apply {0} HW changes", total)
                        : UiLang.T("已匹配当前硬件", "Already Matched");
                };
                includePic.CheckedChanged += delegate { refreshBtn(); };
                refreshBtn();

                dlg.CancelButton = ButtonAt(dlg, UiLang.T("取消", "Cancel"), 402, 444, 118, 40, ButtonTone.Secondary, ButtonGlyph.None,
                    delegate { dlg.DialogResult = DialogResult.Cancel; }, false);
                return ShowReview(dlg) == DialogResult.OK;
            }
        }

        // The Intel runtime reads options.ini as well as the F10 multiplier.
        static Dictionary<string, string> PictureRuntimeChanges(HardwareAdaptivePlan plan, Dictionary<string, string> current)
        {
            var changes = new Dictionary<string, string>();
            if (GetVal(plan.RecommendedPicture, "frame_generator", "") == "xess"
                && GetVal(plan.RecommendedPicture, "frame_generation", "") == "2x")
            {
                if (current["xefg_mult"] != "2") changes["xefg_mult"] = "2";
                if (current["xefg_unlock"] != "off") changes["xefg_unlock"] = "off";
            }
            return changes;
        }

        void ApplyHardwarePlan(HardwareAdaptivePlan plan, bool includePicture)
        {
            if (plan == null) return;
            SavePresetSnapshot();
            var before = lastPresetSnapshot.Options;
            var changes = plan.Options.Where(kv => before[kv.Key] != kv.Value).ToDictionary(kv => kv.Key, kv => kv.Value);
            if (includePicture)
                foreach (var kv in PictureRuntimeChanges(plan, before)) changes.Add(kv.Key, kv.Value);
            lastPresetSnapshot.ChangesMode = plan.ConsoleMode != null && mode.SelectedIndex != (plan.ConsoleMode == "x" ? 1 : 0);
            lastPresetSnapshot.PictureKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

            bool prevLoading = loading;
            loading = true;
            try
            {
                if (plan.ConsoleMode == "x") mode.SelectedIndex = 1;
                else if (plan.ConsoleMode == "s") mode.SelectedIndex = 0;

                lastPresetSnapshot.OptionKeys.UnionWith(changes.Keys);
                ApplyOptionValues(changes, true);

                if (includePicture && plan.RecommendedPicture.Count > 0)
                {
                    foreach (var kv in plan.RecommendedPicture)
                    {
                        if (string.Equals(GetSettingValue(kv.Key), kv.Value, StringComparison.OrdinalIgnoreCase)) continue;
                        lastPresetSnapshot.PictureKeys.Add(kv.Key);
                        SetSettingComboValue(kv.Key, kv.Value);
                        if (kv.Key == "frame_rate") SetComboByValue(rateRun, kv.Value);
                        SetSettingDirty(kv.Key);
                        UpdateSettingRowAppearance(kv.Key);
                    }
                }
            }
            finally { loading = prevLoading; }

            evaluatedHardwareFingerprint = plan.Profile.Fingerprint;
            MarkUnsaved();
            UpdateModifiedCounters();
            UpdateSummaryBadges();
            UpdateLivePipelinePreview();
            if (tabBuilt[1] && pictureModifiedOnly != null && pictureModifiedOnly.Checked) ReflowPictureGroups();
            if (tabBuilt[2]) ApplyUntestedFilter();
            ShowStatus(UiLang.Format("已按本机硬件（{0}）应用自适应配置（保存前可点击「撤销预设」恢复）。",
                "Applied hardware-adaptive tuning ({0}). Click Undo Preset before saving to revert.",
                plan.Profile.ShortSummary()), Theme.Accent);
        }

        void ApplyHardwareRuntimeRecommendations()
        {
            HardwareProfile profile = CurrentHardwareProfile();
            HardwareAdaptivePlan plan = HardwareAdaptiveAdvisor.BuildPlan(profile, HasXeRuntime(), HasXeSrRuntime());
            ApplyHardwarePlan(plan, false);
        }

        void MarkUnsaved()
        {
            if (hasUnsavedChanges) return;
            hasUnsavedChanges = true;
            if (unsavedBadge != null) unsavedBadge.Visible = true;
        }

        void ClearUnsaved()
        {
            hasUnsavedChanges = false;
            if (unsavedBadge != null) unsavedBadge.Visible = false;
        }

        void OnUiTick()
        {
            if (runningProcess != null && !stoppingGame)
                UpdateRunningButtonText();
            if (WindowState == FormWindowState.Minimized) return;
            telemetryTickCounter++;
            if (telemetryTickCounter >= 2)
            {
                telemetryTickCounter = 0;
                RefreshHardwareTelemetry();
            }
        }

        void RefreshHardwareTelemetry()
        {
            double usedPhys, totalPhys, usedCommit, totalCommit;
            if (!HardwareInfo.DetectMemoryStatus(out usedPhys, out totalPhys, out usedCommit, out totalCommit))
                return;

            float physRatio = totalPhys > 0 ? (float)(usedPhys / totalPhys) : 0f;
            float commitRatio = totalCommit > 0 ? (float)(usedCommit / totalCommit) : 0f;
            double commitFree = Math.Max(0.0, totalCommit - usedCommit);

            string nextPhys = UiLang.Format("物理内存    {0:0.0} / {1:0.0} GiB", "RAM         {0:0.0} / {1:0.0} GiB", usedPhys, totalPhys);
            if (nextPhys != lastPhysMemText)
            {
                lastPhysMemText = nextPhys;
                physMemLabel.Text = nextPhys;
            }
            physMemBar.Value01 = physRatio;
            physMemBar.BarColor = physRatio > 0.88f ? Theme.Danger : (physRatio > 0.75f ? Theme.WarnText : Theme.Accent);

            string nextCommit = UiLang.Format("系统提交    {0:0.0} / {1:0.0} GiB", "Commit      {0:0.0} / {1:0.0} GiB", usedCommit, totalCommit);
            if (nextCommit != lastCommitMemText)
            {
                lastCommitMemText = nextCommit;
                commitMemLabel.Text = nextCommit;
            }
            commitMemBar.Value01 = commitRatio;
            commitMemBar.BarColor = commitFree < 4.0 ? Theme.Danger : (commitFree < 7.0 ? Theme.WarnText : Theme.AccentCyan);

            string nextAdv;
            Color nextAdvColor;
            if (commitFree < 4.0)
            {
                nextAdv = UiLang.Format("提交余量偏低 ({0:0.0} GB)，建议增大虚拟内存", "Low commit headroom ({0:0.0} GB), raise pagefile", commitFree);
                nextAdvColor = Theme.WarnText;
            }
            else if (totalCommit < 36.0 && totalPhys <= 17.0)
            {
                nextAdv = lowRamGuard.Checked
                    ? UiLang.Format("已禁用历史热管线常驻（提交上限 {0:0} GB）", "Hot pipeline residency off (commit {0:0} GB)", totalCommit)
                    : UiLang.Format("提交上限偏紧（{0:0} GB），请检查分页文件", "Tight commit limit ({0:0} GB), check pagefile", totalCommit);
                nextAdvColor = lowRamGuard.Checked ? Theme.InkSecondary : Theme.WarnText;
            }
            else
            {
                nextAdv = UiLang.Format("提交余量    {0:0.0} GiB", "Commit Free {0:0.0} GiB", commitFree);
                nextAdvColor = Theme.Accent;
            }
            if (nextAdv != lastMemAdvText)
            {
                lastMemAdvText = nextAdv;
                memAdvisoryBadge.Text = nextAdv;
                memAdvisoryBadge.ForeColor = nextAdvColor;
            }

            if (tipAdvisoryLabel != null)
            {
                string nextTip;
                Color nextTipColor;
                if (commitFree < 4.0)
                {
                    nextTip = UiLang.Format(
                        "警告：当前提交余量仅 {0:0.0} GB，建议关闭后台占用内存的程序或增大虚拟内存。",
                        "Warning: Only {0:0.0} GB commit headroom remaining. Close memory-heavy apps or enlarge pagefile.",
                        commitFree);
                    nextTipColor = Theme.WarnText;
                }
                else if (totalPhys <= 17.0 && totalCommit < 36.0)
                {
                    nextTip = UiLang.Format(
                        "当前系统提交上限约 {0:0} GB，建议结合实际提交峰值和转储需求检查分页文件设置。",
                        "System commit limit is ~{0:0} GB. Review pagefile size for peak commit and crash dumps.",
                        totalCommit);
                    nextTipColor = Theme.WarnText;
                }
                else if (!string.IsNullOrEmpty(hardwareAdaptNotice))
                {
                    nextTip = hardwareAdaptNotice;
                    nextTipColor = Theme.Accent;
                }
                else
                {
                    nextTip = UiLang.T("F9 查看实际帧率与显存。遇到卡顿可按 Ctrl+F1 在日志中标记。", "F9 shows live FPS and VRAM. Press Ctrl+F1 to mark a hitch in the log.");
                    nextTipColor = Theme.InkMuted;
                }
                if (nextTip != lastTipAdvText)
                {
                    lastTipAdvText = nextTip;
                    tipAdvisoryLabel.Text = nextTip;
                    tipAdvisoryLabel.ForeColor = nextTipColor;
                    if (activeTabIndex == 0) ReflowWorkspace();
                }
            }
        }

        void UpdateRunningButtonText()
        {
            if (runningProcess == null || stoppingGame) return;
            string elapsed = "";
            if (runStartedAt.HasValue)
            {
                TimeSpan span = DateTime.UtcNow - runStartedAt.Value;
                if (span.TotalHours >= 1.0)
                    elapsed = " " + ((int)span.TotalHours).ToString(CultureInfo.InvariantCulture) + ":" + span.Minutes.ToString("00", CultureInfo.InvariantCulture) + ":" + span.Seconds.ToString("00", CultureInfo.InvariantCulture);
                else
                    elapsed = " " + ((int)span.TotalMinutes).ToString("00", CultureInfo.InvariantCulture) + ":" + span.Seconds.ToString("00", CultureInfo.InvariantCulture);
            }
            start.Text = UiLang.T("运行中", "Running") + elapsed;
        }

        void UpdateButtons()
        {
            bool runtimeOk = RuntimeExists();
            bool isRunning = runningProcess != null;
            bool dependencyBusy = dependencyCheckInFlight || dependencyDownloadInFlight;
            save.Enabled = runtimeOk && !isRunning && !dependencyBusy;
            start.Enabled = isRunning ? !stoppingGame : runtimeOk && !dependencyBusy;
            AcceptButton = isRunning ? null : start;

            if (isRunning)
            {
                if (stoppingGame)
                {
                    start.Tone = ButtonTone.Secondary;
                    start.Glyph = ButtonGlyph.Stop;
                    start.Text = UiLang.T("正在关闭…", "Stopping…");
                    start.HoverText = null;
                }
                else
                {
                    start.Tone = ButtonTone.Running;
                    start.Glyph = ButtonGlyph.Stop;
                    UpdateRunningButtonText();
                    start.HoverText = UiLang.T("点击关闭游戏", "Click to Stop Game");
                }
            }
            else
            {
                start.Tone = ButtonTone.Primary;
                start.Glyph = ButtonGlyph.Play;
                start.Text = preload.Checked ? UiLang.T("开始预编译", "Start Precompile") : UiLang.T("启动游戏", "Launch Game");
                start.HoverText = null;
            }
            start.Invalidate();

            runtimeStatusLabel.Text = runtimeOk ? UiLang.T("运行环境就绪", "Runtime Ready") : UiLang.T("缺少运行文件", "Runtime Missing");
            runtimeStatusLabel.ForeColor = runtimeOk ? Theme.InkPrimary : Theme.WarnText;
            runtimeDotColor = runtimeOk ? Theme.Accent : Theme.WarnText;
            if (runtimeDotPanel != null) runtimeDotPanel.Invalidate();
        }

        void UpdateGameDirBadge()
        {
            bool valid = TryValidFolder(game.Text, LauncherDirectory) != null;
            gameDirStatusBadge.Text = valid ? UiLang.T("已定位程序", "Game Found") : UiLang.T("未找到目录", "Not Found");
            gameDirStatusBadge.PillBackColor = valid ? Theme.AccentSoft : Theme.WarnBg;
            gameDirStatusBadge.PillForeColor = valid ? Theme.Accent : Theme.WarnText;
            gameDirStatusBadge.PillBorderColor = valid ? Theme.AccentBorder : Theme.WarnBorder;
            gameDirStatusBadge.Invalidate();
        }

        void UpdateSummaryBadges()
        {
            string consoleTag = mode.SelectedIndex == 1 ? "XSX" : "XSS";
            string consoleLabel = mode.SelectedIndex == 1 ? "Series X" : "Series S";
            navButtons[0].SetBadge(consoleTag, false);

            string resVal = EffectiveResolution();
            string resShort = resVal == "2560x1440" ? "1440p" : (resVal == "1920x1080" ? "1080p" : (resVal == "3840x2160" ? "4K" : (string.Equals(resVal, "default", StringComparison.OrdinalIgnoreCase) ? UiLang.T("默认", "Default") : resVal)));
            runSummaryBadge.Text = UiLang.T("运行模式 ", "Mode ") + consoleLabel + " · " + resShort;
            hints.SetToolTip(runSummaryBadge, runSummaryBadge.Text + Environment.NewLine
                + UiLang.T("运行模式控制虚拟主机资源，画质方案可单独指定底座。", "Console mode controls virtual hardware. Presets choose a separate graphics base."));
            runSummaryBadge.Invalidate();

            string profVal = GetVal(controlValues, "profile", "modern");
            string profShort = profVal == "classic" ? UiLang.T("经典", "Classic") : (profVal == "custom" ? UiLang.T("自定", "Custom") : UiLang.T("现代", "Modern"));
            string profFull = profVal == "classic" ? UiLang.T("预设：经典 PC", "Profile: Classic PC") : (profVal == "custom" ? UiLang.T("预设：自定义", "Profile: Custom") : UiLang.T("预设：现代 PC", "Profile: Modern PC"));
            navButtons[3].SetBadge(profShort, profVal == "custom");
            controlsProfileBadge.Text = profFull;
            controlsProfileBadge.PillBackColor = profVal == "custom" ? Theme.AccentSoft : Theme.InfoBg;
            controlsProfileBadge.PillForeColor = profVal == "custom" ? Theme.Accent : Theme.InfoText;
            controlsProfileBadge.PillBorderColor = profVal == "custom" ? Theme.AccentBorder : Theme.BorderSubtle;
            controlsProfileBadge.Invalidate();
        }

        string GetSettingValue(string key)
        {
            string val;
            if (settingsValues.TryGetValue(key, out val) && !string.IsNullOrEmpty(val)) return val;
            return "default";
        }

        bool IsSettingModified(string key)
        {
            string val = GetSettingValue(key);
            return !string.Equals(val, "default", StringComparison.OrdinalIgnoreCase);
        }

        void UpdateSettingRowAppearance(string key)
        {
            DarkComboBox combo;
            Label label;
            if (!settingCombos.TryGetValue(key, out combo) || !settingLabels.TryGetValue(key, out label)) return;
            SettingChoice choice = combo.SelectedItem as SettingChoice;
            bool modified = choice != null && !string.Equals(choice.Value, "default", StringComparison.OrdinalIgnoreCase);
            label.ForeColor = modified ? Theme.Accent : Theme.InkPrimary;
            label.Font = modified ? fontBold : Font;
            combo.HighlightModified = modified;

            DarkButton resetBtn;
            if (settingResetBtns.TryGetValue(key, out resetBtn))
                resetBtn.Visible = modified;
        }

        void UpdateModifiedCounters()
        {
            int picCount = 0;
            foreach (SettingDef def in F10SettingsCatalog.PictureSettings)
            {
                if (IsSettingModified(def.Key)) picCount++;
            }
            pictureModifiedBadge.Text = UiLang.Format("已修改 {0} / {1}", "Modified {0} / {1}", picCount, F10SettingsCatalog.PictureSettings.Length);
            pictureModifiedBadge.PillBackColor = picCount > 0 ? Theme.AccentSoft : Theme.BgSurfaceAlt;
            pictureModifiedBadge.PillForeColor = picCount > 0 ? Theme.Accent : Theme.InkSecondary;
            pictureModifiedBadge.PillBorderColor = picCount > 0 ? Theme.AccentBorder : Theme.BorderSubtle;
            pictureModifiedBadge.Invalidate();
            navButtons[1].SetBadge(picCount > 0 ? picCount.ToString(CultureInfo.InvariantCulture) : "", picCount > 0);
            hints.SetToolTip(navButtons[1], UiLang.Format("画面页有 {0} 个非默认设置。数字不是预设档位数。", "{0} non-default picture setting(s). Not a preset count.", picCount));

            int untCount = 0;
            var catCounts = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
            foreach (SettingDef def in F10SettingsCatalog.UntestedSettings)
            {
                if (IsSettingModified(def.Key))
                {
                    untCount++;
                    int c;
                    catCounts.TryGetValue(def.Category, out c);
                    catCounts[def.Category] = c + 1;
                }
            }
            untestedModifiedBadge.Text = UiLang.Format("已修改 {0} / {1}", "Modified {0} / {1}", untCount, F10SettingsCatalog.UntestedSettings.Length);
            untestedModifiedBadge.PillBackColor = untCount > 0 ? Theme.AccentSoft : Theme.BgSurfaceAlt;
            untestedModifiedBadge.PillForeColor = untCount > 0 ? Theme.Accent : Theme.InkSecondary;
            untestedModifiedBadge.PillBorderColor = untCount > 0 ? Theme.AccentBorder : Theme.BorderSubtle;
            untestedModifiedBadge.Invalidate();
            navButtons[2].SetBadge(untCount > 0 ? untCount.ToString(CultureInfo.InvariantCulture) : "", untCount > 0);

            for (int i = 0; i < untestedCatChips.Count; i++)
            {
                FilterChip chip = untestedCatChips[i];
                string catLabel = UiLang.Tr(chip.ValueTag);
                if (chip.ValueTag == "全部")
                {
                    chip.Text = untCount > 0 ? (catLabel + " · " + untCount) : catLabel;
                }
                else
                {
                    int c;
                    catCounts.TryGetValue(chip.ValueTag, out c);
                    chip.Text = c > 0 ? (catLabel + " · " + c) : catLabel;
                }
            }
        }

        void SetSettingComboValue(string key, string value)
        {
            string clean = (value ?? "default").Trim();
            if (clean.Length == 0) clean = "default";
            settingsValues[key] = clean;
            if (key.Equals("resolution", StringComparison.OrdinalIgnoreCase))
            {
                ApplyResolutionAspectFilter();
                return;
            }

            DarkComboBox combo;
            if (!settingCombos.TryGetValue(key, out combo)) return;
            for (int i = 0; i < combo.Items.Count; i++)
            {
                SettingChoice choice = combo.Items[i] as SettingChoice;
                if (choice != null && string.Equals(choice.Value, clean, StringComparison.OrdinalIgnoreCase))
                {
                    combo.SelectedIndex = i;
                    return;
                }
            }
            // 若 settings.ini 含有未预设的值，动态加入以防误覆盖
            var custom = new SettingChoice(clean, clean == "dlss" && HardwareInfo.IsAmd(detectedGpuName) ? "DLSS (NVIDIA RTX)" : clean);
            combo.Items.Add(custom);
            combo.SelectedIndex = combo.Items.Count - 1;
        }

        static void SetComboByValue(DarkComboBox combo, string value)
        {
            if (combo == null) return;
            for (int i = 0; i < combo.Items.Count; i++)
            {
                SettingChoice choice = combo.Items[i] as SettingChoice;
                if (choice != null && string.Equals(choice.Value, value, StringComparison.OrdinalIgnoreCase))
                {
                    combo.SelectedIndex = i;
                    return;
                }
            }
            if (combo.Items.Count > 0) combo.SelectedIndex = 0;
        }

        static string GetComboValue(DarkComboBox combo, string fallback)
        {
            if (combo == null) return fallback;
            SettingChoice choice = combo.SelectedItem as SettingChoice;
            return choice != null ? choice.Value : fallback;
        }

        static string NormalizeBinary(string raw)
        {
            string s = (raw ?? "").Trim().ToLowerInvariant();
            return (s == "1" || s == "on" || s == "true") ? "1" : "0";
        }

        static int DisconnectIndex(Dictionary<string, string> map)
        {
            string mode;
            if (!map.TryGetValue("pad_disconnect", out mode))
            {
                string legacy;
                if (!map.TryGetValue("drop_pause", out legacy)) mode = "grace";
                else mode = legacy.Trim().Equals("on", StringComparison.OrdinalIgnoreCase) ? "pause" : "normal";
            }
            return Math.Max(0, Array.IndexOf(DisconnectModes, mode.Trim().ToLowerInvariant()));
        }

        static string GetVal(Dictionary<string, string> map, string key, string fallback)
        {
            string val;
            return map.TryGetValue(key, out val) && !string.IsNullOrEmpty(val) ? val : fallback;
        }

        static void LoadOptionCombo(DarkComboBox combo, int standardCount, Dictionary<string, string> map,
            string key, string fallback, string unit = "")
        {
            while (combo.Items.Count > standardCount) combo.Items.RemoveAt(combo.Items.Count - 1);
            string value;
            if (!map.TryGetValue(key, out value)) value = fallback;
            value = value.Trim().ToLowerInvariant();
            for (int i = 0; i < combo.Items.Count; i++)
            {
                var choice = (SettingChoice)combo.Items[i];
                if (choice.Value != value) continue;
                combo.SelectedIndex = i;
                return;
            }
            bool valid = IsValidOptionValue(key, value);
            string label = valid ? value + unit : (value.Length == 0 ? "∅" : value);
            combo.Items.Add(new SettingChoice(value, label + (valid ? "（自定义）" : "（无效）"),
                label + (valid ? " (Custom)" : " (Invalid)")));
            combo.SelectedIndex = combo.Items.Count - 1;
        }

        void SetSettingDirty(string key)
        {
            if (!string.IsNullOrEmpty(key)) dirtySettingKeys.Add(key);
        }

        static bool IsValidSettingValue(SettingDef def, string value)
        {
            if (def == null) return false;
            string trimmed = (value ?? "").Trim();
            if (trimmed.Length == 0) return false;
            if (def.Choices != null && def.Choices.Length > 0)
            {
                for (int i = 0; i < def.Choices.Length; i++)
                {
                    if (string.Equals(def.Choices[i].Value, trimmed, StringComparison.OrdinalIgnoreCase))
                        return true;
                }
                return false;
            }
            return IsValidOptionValue(def.Key, trimmed.ToLowerInvariant());
        }

        static readonly string[] ManualOptionKeys = {
            "cull_area_f64", "engine_pools", "engine_fixes", "hair_tile_shadows", "small_light_occlusion",
            "native_jobs", "fence_polls", "lighting_front", "upscaler_keep_taa", "mesh_link", "heap_nonuniform"
        };

        static bool IsValidOptionValue(string key, string norm)
        {
            if (string.IsNullOrWhiteSpace(key)) return false;
            key = key.Trim().ToLowerInvariant();
            if (key == "texevents_soft_mb") {
                int mb;
                return Regex.IsMatch(norm ?? "", "^[0-9]{1,4}$") && int.TryParse(norm,out mb) && mb>=32 && mb<=1024;
            }
            if (RuntimeKeys.Contains(key)) return norm=="off" || norm=="on" ||
                ((key=="fg_car_fix" || key=="fg_edge_fix") && norm=="stock");
            if (string.Equals(key, "fsr_custom_path", StringComparison.OrdinalIgnoreCase))
                return string.IsNullOrEmpty(norm)
                    || (norm.IndexOfAny(Path.GetInvalidPathChars()) < 0 && norm.IndexOf('\r') < 0 && norm.IndexOf('\n') < 0);
            if (string.IsNullOrEmpty(norm)) return false;
            switch (key)
            {
                case "frame_rate": return F10SettingsCatalog.FrameRateChoices.Any(c => c.Value == norm);
                case "gpu_pools": return norm == "off" || norm == "auto";
                case "rt_reflections": return norm == "default" || norm == "off";
                case "rt_lighting": return norm == "default" || norm == "off";
                case "rt_shadows": return norm == "default" || norm == "off";
                case "sun_atlas": return norm == "off" || norm == "on";
                case "dualsense_bluetooth": return F10SettingsCatalog.DualSenseBluetoothChoices.Any(c => c.Value == norm);
                case "input": return Array.IndexOf(InputValues, norm) >= 0;
                case "prompts": return Array.IndexOf(PromptValues, norm) >= 0;
                case "gpu_queue": return Array.IndexOf(QueueValues, norm) >= 0;
                case "cpu_priority": return Array.IndexOf(CpuPriorityValues, norm) >= 0;
                case "preload_threads": return Regex.IsMatch(norm, @"\A(default|[1-9]|[12][0-9]|3[0-2])\z");
                case "frame_pacing": return Array.IndexOf(FramePacingValues, norm) >= 0;
                case "swapchain_buffers": return Array.IndexOf(SwapchainBufferValues, norm) >= 0;
                case "xefg_mult": return Array.IndexOf(XefgMultValues, norm) >= 0;
                case "anisotropy": return Array.IndexOf(AnisotropyValues, norm) >= 0 || Array.IndexOf(AnisotropyValues, norm + "x") >= 0;
                case "fsr_version": return Array.IndexOf(FsrVersionValues, norm) >= 0;
                case "rt_stage_post_build":
                case "driver_cache_warm":
                case "large_pages":
                    return norm == "auto" || norm == "on" || norm == "off";
                case "low_ram_guard":
                case "xefg_unlock":
                case "xefg_pacing":
                case "placed_unmap_evict":
                case "record_pool":
                case "d16_depth_bias":
                case "mvfg_interface":
                case "crash_dump":
                case "physical_keys":
                case "pause_menu":
                case "even_pacing":
                case "d3d12_dred":
                case "owned_slab":
                case "hdr":
                case "session_watch":
                case "residency_alias_pool":
                case "audio_lock":
                    return norm == "on" || norm == "off";
            }
            if (string.Equals(key, "stream_budget", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "card_budget", StringComparison.OrdinalIgnoreCase))
            {
                if (norm == "default") return true;
                int mb;
                return Regex.IsMatch(norm, @"\A[1-9][0-9]{0,6}\z")
                    && int.TryParse(norm, NumberStyles.None, CultureInfo.InvariantCulture, out mb)
                    && mb <= 1048576;
            }
            if (string.Equals(key, "fsr_fg_version", StringComparison.OrdinalIgnoreCase))
                return Regex.IsMatch(norm, @"\A(default|[0-9]+(\.[0-9]+){0,2})\z");
            if (string.Equals(key, "fsr_proxy", StringComparison.OrdinalIgnoreCase))
                return norm == "on" || norm == "off";
            if (string.Equals(key, "display_mode", StringComparison.OrdinalIgnoreCase))
                return norm == "default" || norm == "borderless" || norm == "windowed";
            if (string.Equals(key, "pack_copies", StringComparison.OrdinalIgnoreCase))
                return norm == "default" || norm == "on" || norm == "off";
            if (string.Equals(key, "pipeline_wait_ms", StringComparison.OrdinalIgnoreCase))
                return Regex.IsMatch(norm, @"\A(0|[1-9][0-9]{0,3})\z");
            if (string.Equals(key, "keep_world_load", StringComparison.OrdinalIgnoreCase))
                return norm == "on" || norm == "off";
            if (string.Equals(key, "wait_spin_us", StringComparison.OrdinalIgnoreCase))
            {
                int spin;
                return Regex.IsMatch(norm, @"\A(0|[1-9][0-9]{0,2})\z")
                    && int.TryParse(norm, NumberStyles.Integer, CultureInfo.InvariantCulture, out spin)
                    && spin <= 200;
            }
            if (string.Equals(key, "dstorage_staging_mb", StringComparison.OrdinalIgnoreCase))
            {
                if (norm == "default") return true;
                int mb;
                return Regex.IsMatch(norm, @"\A[1-9][0-9]{0,2}\z")
                    && int.TryParse(norm, NumberStyles.Integer, CultureInfo.InvariantCulture, out mb)
                    && mb >= 16 && mb <= 512;
            }
            if (string.Equals(key, "kept_mips_mb", StringComparison.OrdinalIgnoreCase))
            {
                if (norm == "default") return true;
                int mb;
                return Regex.IsMatch(norm, @"\A(0|[1-9][0-9]{0,4})\z")
                    && int.TryParse(norm, NumberStyles.Integer, CultureInfo.InvariantCulture, out mb)
                    && mb <= 16384;
            }
            if (string.Equals(key, "hide_pipeline_banner", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "subrender_tls_cache", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "rt_update_cache", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "staging_gpu_upload", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "subrender_order", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "async_gamesave", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "warm_compute", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "gi_reflect_fix", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "amd_plain_branches", StringComparison.OrdinalIgnoreCase))
                return norm == "on" || norm == "off";
            if (string.Equals(key, "record_priority_level", StringComparison.OrdinalIgnoreCase))
                return norm == "2" || norm == "1";
            if (string.Equals(key, "copy_enhanced_barrier", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "retire_hold_heaps", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "dualsense_triggers", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "dualsense_haptics", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "dualsense_speaker", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "dualsense_police_radio", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "dualsense_lowpass", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "dualsense_speed_limiter", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "off" || norm == "on";
            if (string.Equals(key, "amd_fast_fp", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "safe" || norm == "full" || norm == "off";
            if (string.Equals(key, "native_fp16", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "on" || norm == "fast" || norm == "off";
            if (string.Equals(key, "dstorage_priority", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "normal" || norm == "below";
            if (string.Equals(key, "dualsense_trigger_style", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "enhanced" || norm == "game" || norm == "off";
            if (string.Equals(key, "dualsense_speaker_db", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(DualSenseSpeakerDbValues, norm) >= 0;
            if (string.Equals(key, "dualsense_trigger_l2", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "dualsense_trigger_r2", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(DualSenseSideIntensityValues, norm) >= 0;
            if (string.Equals(key, "tree_trace", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "tree_handoff", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "gpu_progress", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "stream_trace", StringComparison.OrdinalIgnoreCase))
                return norm == "on" || norm == "off";
            if (string.Equals(key, "precompile_guard", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "on" || norm == "off";
            if (string.Equals(key, "tree_lod_scale", StringComparison.OrdinalIgnoreCase))
                return Regex.IsMatch(norm, @"\A(?:[1-9]|10)\z");
            if (string.Equals(key, "pad_disconnect", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(DisconnectModes, norm) >= 0;
            if (string.Equals(key, "tree_request_margin", StringComparison.OrdinalIgnoreCase))
            {
                double margin;
                return norm == "auto"
                    || (Regex.IsMatch(norm, @"\A(?:0|[1-9][0-9]?)(?:\.[0-9]+)?\z")
                        && double.TryParse(norm, NumberStyles.Float, CultureInfo.InvariantCulture, out margin)
                        && margin >= 0.0 && margin <= 20.0);
            }
            if (string.Equals(key, "dstorage_budget", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "3" || norm == "4";
            if (string.Equals(key, "staging_pool_mb", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "16" || norm == "32";
            if (string.Equals(key, "staging_threshold_mb", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "4" || norm == "16";
            if (string.Equals(key, "console_preset", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(ConsolePresetValues, norm) >= 0;
            if (string.Equals(key, "rain_fix", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "gi_downgrade_fix", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "water_disturber_order", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "heat_haze", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "sound_threads", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "neural_rendering", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "pager_decommit", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "tex_keep_hot", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "early_depth_recover", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "wave_uniform_opt", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "remap_read_backoff", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "xmem_reject_small_2m", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "sparse_retain", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "async_log", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "cable_aa", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "key_pedals", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "pad_awake", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "retail_guards", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "no_mods", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "drop_pause", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "rt_compact_prebuilt", StringComparison.OrdinalIgnoreCase))
                return norm == "on" || norm == "off";
            if (string.Equals(key, "title_priority_max", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(TitlePriorityMaxValues, norm) >= 0;
            if (string.Equals(key, "rdna3_wire_no_conservative", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(Rdna3WireNoConservativeValues, norm) >= 0;
            if (string.Equals(key, "rdna3_lod_crossfade", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(Rdna3LodCrossfadeValues, norm) >= 0;
            if (string.Equals(key, "tex_block_mb", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(TexBlockMbValues, norm) >= 0;
            if (string.Equals(key, "alias_tiled_amd", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(AliasTiledAmdValues, norm) >= 0;
            if (string.Equals(key, "alias_overlap_limit", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(AliasOverlapLimitValues, norm) >= 0;
            if (string.Equals(key, "opt_occlusion", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "mfg_unlocker", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "vram_reserve", StringComparison.OrdinalIgnoreCase)
                || string.Equals(key, "clean_shadows", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "on" || norm == "off";
            if (string.Equals(key, "mip_bias", StringComparison.OrdinalIgnoreCase))
            {
                double bias;
                return norm == "auto-soft" || norm == "auto" || norm == "off" || norm == "default"
                    || (double.TryParse(norm, NumberStyles.Float, CultureInfo.InvariantCulture, out bias) && bias >= -16.0 && bias <= 15.99);
            }
            if (string.Equals(key, "dlss_preset", StringComparison.OrdinalIgnoreCase))
                return norm == "auto" || norm == "default" || Regex.IsMatch(norm, @"\A([a-oA-O]|[0-9]|1[0-5])\z");
            if (string.Equals(key, "dlss_bias_mask", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(DlssBiasMaskValues, norm) >= 0;
            if (string.Equals(key, "fg_camera_mode", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(FgCameraModeValues, norm) >= 0;
            if (string.Equals(key, "fg_backend", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(FgBackendValues, norm) >= 0;
            if (string.Equals(key, "nr_scale", StringComparison.OrdinalIgnoreCase))
            {
                double s;
                return double.TryParse(norm, NumberStyles.Float, CultureInfo.InvariantCulture, out s) && s >= 0.5 && s <= 1.0;
            }
            if (string.Equals(key, "nr_reuse", StringComparison.OrdinalIgnoreCase))
                return norm == "0" || norm == "1" || norm == "2" || norm == "3";
            if (string.Equals(key, "frame_latency", StringComparison.OrdinalIgnoreCase))
                return Array.IndexOf(FrameLatencyValues, norm) >= 0;
            if (key == "heap_nonuniform")
                return Regex.IsMatch(norm, @"\A(on|off|(default|(?:0x)?[0-9a-f]{16})(\s*,\s*(default|(?:0x)?[0-9a-f]{16}))*)\z");
            return Array.IndexOf(ManualOptionKeys, key) >= 0 && (norm == "on" || norm == "off");
        }

        static void ValidateOptionValue(string key, string value)
        {
            if (IsValidOptionValue(key, value)) return;
            switch (key)
            {
                case "stream_budget":
                    throw new InvalidOperationException(UiLang.Tr("流式预算须为 default 或 1 到 1048576 MiB。"));
                case "card_budget":
                    throw new InvalidOperationException(UiLang.Tr("显存上限须为 default 或 1 到 1048576 MiB。"));
                case "tree_request_margin":
                    throw new InvalidOperationException(UiLang.T("树木请求余量须为 auto 或 0 到 20 米，小数用点号。",
                        "Tree request margin must be auto or 0 to 20 metres. Use a decimal point."));
                case "fsr_custom_path":
                    throw new InvalidOperationException(UiLang.T("外置 FSR 路径包含无效字符或换行符。",
                        "External FSR path contains invalid characters or line breaks."));
                default:
                    throw new InvalidOperationException(UiLang.Format("请修正 options.ini 中的 {0} = {1}。",
                        "Correct {0} = {1} in options.ini.", key, value));
            }
        }

        string EnsureSettingsIniPath()
        {
            if (string.IsNullOrEmpty(settingsIniPath) || !File.Exists(settingsIniPath))
                settingsIniPath = ResolveSettingsIniPath();
            return settingsIniPath;
        }

        void UpdateControlsFileStatusLabel()
        {
            bool exists = File.Exists(ControlsPath);
            ctrlFileStatusLabel.Text = exists
                ? UiLang.T("已加载 Cinder\\controls.ini（未修改控制页时不会重写）", "Loaded Cinder\\controls.ini (preserved unless Controls tab is edited)")
                : UiLang.T("尚未生成 controls.ini（沿用运行包默认，修改并保存后生成）", "controls.ini not created yet (using runtime defaults until edited & saved)");
            ctrlFileStatusLabel.ForeColor = exists ? Theme.InfoText : Theme.InkMuted;
        }

        static string ResolveSettingsIniPath()
        {
            string preferred = Path.Combine(CinderRoot, "data", "7952987A", "settings.ini");
            if (File.Exists(preferred)) return preferred;
            string dataDir = Path.Combine(CinderRoot, "data");
            if (Directory.Exists(dataDir))
            {
                string[] found = Directory.GetFiles(dataDir, "settings.ini", SearchOption.AllDirectories);
                if (found.Length == 1) return found[0];
            }
            return preferred;
        }

        static string ReadConfiguredGameFolder()
        {
            return File.Exists(GameDirFile) ? (File.ReadLines(GameDirFile).FirstOrDefault() ?? "").Trim().Trim('"') : "";
        }

        static bool RuntimeExists()
        {
            return File.Exists(Path.Combine(CinderRoot, "bin", "launch.ps1"))
                && File.Exists(Path.Combine(CinderRoot, "bin", "cinder.exe"));
        }

        string GetRememberedValue(string attr)
        {
            string top = (string)state.Attribute(attr);
            if (!string.IsNullOrEmpty(top)) return top;
            XElement legacy = state.Elements("profile").FirstOrDefault(el => (string)el.Attribute("id") == "amd123");
            return legacy != null ? (string)legacy.Attribute(attr) : null;
        }

        void PersistState(string folder, bool savedOptions = false)
        {
            state.SetAttributeValue("version", "amd131");
            state.SetAttributeValue("game", folder);
            if (savedOptions)
            {
                state.SetAttributeValue("mode", mode.SelectedIndex == 1 ? "x" : "s");
                state.SetAttributeValue("intro", intro.Checked ? "true" : "false");
                state.SetAttributeValue("minimize_on_launch", minimizeOnLaunch.Checked ? "true" : "false");
                state.SetAttributeValue("ui_lang", UiLang.IsEnglish ? "en" : "zh");
                state.SetAttributeValue("low_spec_mode", lowSpecMode);
                state.SetAttributeValue("hardware_auto_adapt", hardwareAutoAdapt.Checked ? "true" : "false");
                HardwareProfile curProf = CurrentHardwareProfile();
                // Re-enabling after a hardware change must leave an unseen machine pending for next startup.
                if (hardwareAutoAdapt.Checked && curProf != null && curProf.HasValidHardware
                    && curProf.Fingerprint == evaluatedHardwareFingerprint)
                    state.SetAttributeValue("hardware_fingerprint", curProf.Fingerprint);
            }
            XElement legacy = state.Elements("profile").FirstOrDefault(el => (string)el.Attribute("id") == "amd123");
            if (legacy != null)
            {
                legacy.SetAttributeValue("game", folder);
                if (savedOptions)
                {
                    legacy.SetAttributeValue("mode", mode.SelectedIndex == 1 ? "x" : "s");
                    legacy.SetAttributeValue("intro", intro.Checked ? "true" : "false");
                }
            }
            WriteLauncherState();
        }

        static string ValidFolder(string path, string baseDir = null)
        {
            if (string.IsNullOrWhiteSpace(path)) return null;
            string expanded = Environment.ExpandEnvironmentVariables(path.Trim().Trim('"'));
            if (!Path.IsPathRooted(expanded) && baseDir != null)
                expanded = Path.Combine(baseDir, expanded);
            string full = Path.GetFullPath(expanded);
            if (File.Exists(full) && string.Equals(Path.GetFileName(full), GameExe, StringComparison.OrdinalIgnoreCase))
                full = Path.GetDirectoryName(full);
            return File.Exists(Path.Combine(full, GameExe)) ? full : null;
        }

        static string TryValidFolder(string path, string baseDir = null)
        {
            try { return ValidFolder(path, baseDir); }
            catch (ArgumentException) { return null; }
            catch (NotSupportedException) { return null; }
            catch (IOException) { return null; }
        }

        static string AutoDetectGameFolder()
        {
            var candidates = new List<string>
            {
                Path.Combine(LauncherDirectory, "GAME"),
                Path.GetFullPath(Path.Combine(LauncherDirectory, "..", "GAME"))
            };
            try
            {
                DirectoryInfo parent = Directory.GetParent(LauncherDirectory);
                if (parent != null && parent.Exists)
                {
                    foreach (DirectoryInfo dir in parent.GetDirectories())
                    {
                        if (!string.Equals(dir.FullName.TrimEnd('\\'), LauncherDirectory.TrimEnd('\\'), StringComparison.OrdinalIgnoreCase))
                            candidates.Add(dir.FullName);
                    }
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }


            foreach (string candidate in candidates)
            {
                string folder = TryValidFolder(candidate);
                if (folder != null) return folder;
            }
            return null;
        }

        void RememberFolder(string path)
        {
            string folder = ValidFolder(path, LauncherDirectory);
            if (folder == null) throw new InvalidOperationException(UiLang.Format("该目录里找不到 {0}。", "{0} was not found in this folder.", GameExe));
            PersistState(folder);
            game.Text = folder;
            ShowStatus(UiLang.Tr("已记住游戏目录。"), Theme.Accent);
        }

        void PickFolder()
        {
            using (var picker = new FolderBrowserDialog { Description = UiLang.Format("选择存放 {0} 的目录", "Select the folder containing {0}", GameExe), ShowNewFolderButton = false })
            {
                if (Directory.Exists(game.Text)) picker.SelectedPath = game.Text;
                if (picker.ShowDialog(this) == DialogResult.OK) RememberFolder(picker.SelectedPath);
            }
        }

        void FindFolder()
        {
            string folder = TryValidFolder(game.Text, LauncherDirectory)
                ?? TryValidFolder(GetRememberedValue("game"), LauncherDirectory)
                ?? TryValidFolder(ReadConfiguredGameFolder(), CinderRoot)
                ?? AutoDetectGameFolder();
            if (folder != null) { RememberFolder(folder); return; }
            ShowStatus(UiLang.Tr("未找到游戏目录，请手动选择。"), Theme.WarnText);
        }

        static Dictionary<string, string> ReadIniFlat(string path)
        {
            var values = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            if (!File.Exists(path)) return values;
            foreach (string line in File.ReadLines(path))
            {
                string trimmedStart = line.TrimStart();
                if (trimmedStart.Length == 0 || trimmedStart.StartsWith(";") || trimmedStart.StartsWith("#") || trimmedStart.StartsWith("["))
                    continue;
                Match rawMatch = OptionLine.Match(line);
                if (rawMatch.Success && string.Equals(rawMatch.Groups[1].Value.Trim(), "fsr_custom_path", StringComparison.OrdinalIgnoreCase))
                {
                    string rawVal = rawMatch.Groups[2].Value.Trim();
                    if (rawVal.StartsWith("\"", StringComparison.Ordinal))
                    {
                        Match quoted = Regex.Match(rawVal, "^\"([^\"]*)\"\\s*(?:[;#].*)?$");
                        // Keep malformed text visible so validation rejects it on save.
                        if (quoted.Success) rawVal = quoted.Groups[1].Value.Trim();
                    }
                    values[rawMatch.Groups[1].Value.Trim()] = rawVal;
                    continue;
                }
                string stripped = StripInlineComment(line);
                if (string.IsNullOrWhiteSpace(stripped) || stripped.TrimStart().StartsWith("[")) continue;
                Match match = OptionLine.Match(stripped);
                if (!match.Success) continue;
                values[match.Groups[1].Value.Trim()] = match.Groups[2].Value.Trim();
            }
            return values;
        }

        static Dictionary<string, Dictionary<string, string>> ReadIniSectioned(string path)
        {
            var sections = new Dictionary<string, Dictionary<string, string>>(StringComparer.OrdinalIgnoreCase);
            if (!File.Exists(path)) return sections;
            string currentSection = "";
            foreach (string line in File.ReadLines(path))
            {
                Match sec = SectionLine.Match(line);
                if (sec.Success)
                {
                    currentSection = sec.Groups[1].Value.Trim();
                    continue;
                }
                string stripped = StripInlineComment(line);
                if (string.IsNullOrWhiteSpace(stripped)) continue;
                Match match = OptionLine.Match(stripped);
                if (!match.Success) continue;
                Dictionary<string, string> secMap;
                if (!sections.TryGetValue(currentSection, out secMap))
                {
                    secMap = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                    sections[currentSection] = secMap;
                }
                secMap[match.Groups[1].Value.Trim()] = match.Groups[2].Value.Trim();
            }
            return sections;
        }

        static readonly SettingDef[] PersistedSettings = F10SettingsCatalog.PictureSettings
            .Concat(F10SettingsCatalog.UntestedSettings)
            .Concat(new[] { F10SettingsCatalog.FrameRateSetting }).ToArray();

        static readonly Dictionary<string, SettingDef> AllSettingDefs = BuildAllSettingDefs();

        static Dictionary<string, SettingDef> BuildAllSettingDefs()
        {
            var map = new Dictionary<string, SettingDef>(StringComparer.OrdinalIgnoreCase);
            for (int i = 0; i < PersistedSettings.Length; i++)
                map[PersistedSettings[i].Key] = PersistedSettings[i];
            return map;
        }

        static Dictionary<string, string> ReadSettingsIni(string path)
        {
            var sectioned = ReadIniSectioned(path);
            var normalized = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            foreach (SettingDef def in PersistedSettings)
            {
                Dictionary<string, string> secMap;
                if (!sectioned.TryGetValue(def.Section, out secMap)) continue;
                string directVal;
                if (secMap.TryGetValue(def.Key, out directVal))
                {
                    normalized[def.Key] = directVal;
                    continue;
                }
                foreach (var kv in secMap)
                {
                    string canon = F10SettingsCatalog.NormalizeSettingKey(kv.Key);
                    if (string.Equals(canon, def.Key, StringComparison.OrdinalIgnoreCase))
                    {
                        normalized[def.Key] = kv.Value;
                        break;
                    }
                }
            }
            return normalized;
        }

        static string StripInlineComment(string line)
        {
            int idx = line.IndexOfAny(new[] { ';', '#' });
            return idx >= 0 ? line.Substring(0, idx) : line;
        }

        static void WriteFlatIni(string path, Dictionary<string, string> changes)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            var lines = File.Exists(path) ? File.ReadAllLines(path).ToList() : new List<string>();
            if (changes.ContainsKey("pad_disconnect"))
                lines.RemoveAll(line => Regex.IsMatch(line, @"^\s*drop_pause\s*=", RegexOptions.IgnoreCase));
            foreach (var change in changes)
            {
                bool preservePath = string.Equals(change.Key, "fsr_custom_path", StringComparison.OrdinalIgnoreCase);
                int index = lines.FindLastIndex(line =>
                {
                    if (preservePath)
                    {
                        string ts = line.TrimStart();
                        if (ts.StartsWith(";") || ts.StartsWith("#")) return false;
                        Match pm = OptionLine.Match(line);
                        return pm.Success && string.Equals(pm.Groups[1].Value.Trim(), change.Key, StringComparison.OrdinalIgnoreCase);
                    }
                    string stripped = StripInlineComment(line);
                    Match m = OptionLine.Match(stripped);
                    return m.Success && string.Equals(m.Groups[1].Value.Trim(), change.Key, StringComparison.OrdinalIgnoreCase);
                });
                string replacement = change.Key + " = " + change.Value;
                if (index < 0) lines.Add(replacement);
                else
                {
                    if (!preservePath)
                    {
                        Match fullMatch = OptionLine.Match(lines[index]);
                        if (fullMatch.Success)
                        {
                            string oldValue = fullMatch.Groups[2].Value;
                            int comment = oldValue.IndexOfAny(new[] { ';', '#' });
                            if (comment >= 0) replacement += " " + oldValue.Substring(comment);
                        }
                    }
                    lines[index] = replacement;
                    // Keep the effective (last) entry and preserve comments on earlier duplicates.
                    for (int i = index - 1; i >= 0; i--)
                    {
                        if (preservePath)
                        {
                            string ts = lines[i].TrimStart();
                            if (ts.StartsWith(";") || ts.StartsWith("#")) continue;
                            Match prevPath = OptionLine.Match(lines[i]);
                            if (!prevPath.Success || !prevPath.Groups[1].Value.Trim().Equals(change.Key, StringComparison.OrdinalIgnoreCase)) continue;
                            lines.RemoveAt(i);
                            continue;
                        }
                        Match previous = OptionLine.Match(StripInlineComment(lines[i]));
                        if (!previous.Success || !previous.Groups[1].Value.Trim().Equals(change.Key, StringComparison.OrdinalIgnoreCase)) continue;
                        int comment = lines[i].IndexOfAny(new[] { ';', '#' });
                        if (comment >= 0) lines[i] = lines[i].Substring(comment);
                        else lines.RemoveAt(i);
                    }
                }
            }
            WriteText(path, string.Join(Environment.NewLine, lines) + Environment.NewLine);
        }

        static void WriteSectionedIni(string path, Dictionary<string, Dictionary<string, string>> sections)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            var lines = File.Exists(path) ? File.ReadAllLines(path).ToList() : new List<string>();

            foreach (var sectionEntry in sections)
            {
                string sectionName = sectionEntry.Key;
                var pending = new Dictionary<string, string>(sectionEntry.Value, StringComparer.OrdinalIgnoreCase);

                string currentSection = "";
                int sectionStart = -1;
                int lastSectionEnd = lines.Count;
                bool inTargetSection = false;
                var writtenInSection = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

                for (int i = 0; i < lines.Count; i++)
                {
                    Match sec = SectionLine.Match(lines[i]);
                    if (sec.Success)
                    {
                        if (inTargetSection) lastSectionEnd = i;
                        currentSection = sec.Groups[1].Value.Trim();
                        inTargetSection = string.Equals(currentSection, sectionName, StringComparison.OrdinalIgnoreCase);
                        if (inTargetSection)
                        {
                            sectionStart = i;
                            lastSectionEnd = lines.Count;
                        }
                        continue;
                    }

                    if (inTargetSection)
                    {
                        string stripped = StripInlineComment(lines[i]);
                        Match opt = OptionLine.Match(stripped);
                        if (opt.Success)
                        {
                            string key = opt.Groups[1].Value.Trim();
                            string canonKey = F10SettingsCatalog.NormalizeSettingKey(key);
                            string newVal;
                            if (pending.TryGetValue(canonKey, out newVal))
                            {
                                string replacement = canonKey + " = " + newVal;
                                Match full = OptionLine.Match(lines[i]);
                                if (full.Success)
                                {
                                    int comment = full.Groups[2].Value.IndexOfAny(new[] { ';', '#' });
                                    if (comment >= 0) replacement += " " + full.Groups[2].Value.Substring(comment);
                                }
                                lines[i] = replacement;
                                pending.Remove(canonKey);
                                writtenInSection.Add(canonKey);
                            }
                            else if (writtenInSection.Contains(canonKey))
                            {
                                lines.RemoveAt(i);
                                i--;
                            }
                        }
                    }
                }

                if (pending.Count > 0)
                {
                    if (sectionStart < 0)
                    {
                        if (lines.Count > 0 && lines[lines.Count - 1].Trim().Length > 0) lines.Add("");
                        lines.Add("[" + sectionName + "]");
                        foreach (var kv in pending) lines.Add(kv.Key + " = " + kv.Value);
                    }
                    else
                    {
                        int insertAt = lastSectionEnd;
                        while (insertAt > sectionStart + 1 && string.IsNullOrWhiteSpace(lines[insertAt - 1]))
                            insertAt--;
                        foreach (var kv in pending)
                        {
                            lines.Insert(insertAt, kv.Key + " = " + kv.Value);
                            insertAt++;
                        }
                    }
                }
            }

            WriteText(path, string.Join(Environment.NewLine, lines) + Environment.NewLine);
        }

        static void OpenFolder(string path)
        {
            if (string.IsNullOrWhiteSpace(path) || !Directory.Exists(path))
                throw new DirectoryNotFoundException(UiLang.T("找不到目录：", "Folder not found: ") + path);
            string fullPath = Path.GetFullPath(path);
            if (fullPath.Length > 3) fullPath = fullPath.TrimEnd('\\');

            try
            {
                using (Process.Start(new ProcessStartInfo
                {
                    FileName = fullPath,
                    UseShellExecute = true,
                    Verb = "open"
                })) { }
                return;
            }
            catch (System.ComponentModel.Win32Exception)
            {
            }
            catch (InvalidOperationException)
            {
            }

            Type shellType = Type.GetTypeFromProgID("Shell.Application");
            if (shellType != null)
            {
                object shell = null;
                try
                {
                    shell = Activator.CreateInstance(shellType);
                    shellType.InvokeMember("Open", System.Reflection.BindingFlags.InvokeMethod, null, shell, new object[] { fullPath });
                    return;
                }
                finally
                {
                    if (shell != null) Marshal.ReleaseComObject(shell);
                }
            }

            throw new InvalidOperationException(UiLang.T("无法打开目录：", "Unable to open folder: ") + fullPath);
        }

        static void WriteText(string path, string text, bool bom = false)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(path));
            var encoding = new UTF8Encoding(bom);
            byte[] bytes = encoding.GetPreamble().Concat(encoding.GetBytes(text)).ToArray();
            if (File.Exists(path) && File.ReadAllBytes(path).SequenceEqual(bytes)) return;
            string temporary = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
            try
            {
                File.WriteAllBytes(temporary, bytes);
                if (File.Exists(path)) File.Replace(temporary, path, null);
                else File.Move(temporary, path);
            }
            finally { if (File.Exists(temporary)) File.Delete(temporary); }
        }

        void RunAction(Action action)
        {
            try { action(); }
            catch (Exception error) { ShowStatus(error.Message, Theme.WarnText); }
        }

        void ShowStatus(string text, Color? color = null)
        {
            Color c = color ?? Theme.InkSecondary;
            status.Text = text;
            status.ForeColor = c;
            statusDotColor = c;
            if (statusDotPanel != null) statusDotPanel.Invalidate();
            hints.SetToolTip(status, text);
        }

        CardPanel Card(Control parent, int x, int y, int width, int height)
        {
            var panel = new CardPanel
            {
                OuterBackColor = parent.BackColor,
                BackColor = Theme.BgSurface,
                FillColor = Theme.BgSurface,
                BorderColor = Theme.BorderSubtle,
                CornerRadius = 10,
                TabStop = false
            };
            panel.SetBounds(x, y, width, height);
            parent.Controls.Add(panel);
            return panel;
        }

        static void AddDivider(Control parent, int x, int y, int width)
        {
            var line = new Panel
            {
                BackColor = Theme.BorderSubtle,
                Bounds = new Rectangle(x, y, width, 1),
                TabStop = false
            };
            parent.Controls.Add(line);
        }

        void ConfigureBadge(Control parent, PillBadge badge, int x, int y, int width, int height, Color bg, Color fg, Color border)
        {
            badge.Font = fontMicro;
            badge.PillBackColor = bg;
            badge.PillForeColor = fg;
            badge.PillBorderColor = border;
            badge.SetBounds(x, y, width, height);
            parent.Controls.Add(badge);
        }

        void Heading(Control parent, string text)
        {
            var label = LabelAt(parent, text, 20, 12, 460, 26, Theme.InkPrimary);
            label.Font = fontHeading;
        }

        Label LabelAt(Control parent, string text, int x, int y, int width, int height, Color color)
        {
            var label = new Label();
            PlaceLabel(parent, label, UiLang.Tr(text), x, y, width, height, color);
            if (parent != null && parent.FindForm() == this) BindText(label, text);
            return label;
        }

        static void PlaceLabel(Control parent, Label label, string text, int x, int y, int width, int height, Color color)
        {
            label.UseMnemonic = false;
            label.Text = text;
            label.ForeColor = color;
            var card = parent as CardPanel;
            label.BackColor = card != null && card.GradientBottomColor != null ? Color.Transparent : parent.BackColor;
            label.TextAlign = ContentAlignment.MiddleLeft;
            label.SetBounds(x, y, width, height);
            parent.Controls.Add(label);
        }

        void ComboAt(Control parent, DarkComboBox combo, int x, int y, int width, string name, object[] choices)
        {
            combo.AccessibleName = UiLang.Tr(name);
            combo.SetBounds(x, y, width, 32);
            combo.Items.AddRange(choices);
            parent.Controls.Add(combo);
            if (parent != null && parent.FindForm() == this)
            {
                allCombos.Add(combo);
                string capName = name;
                RegisterLang(delegate { combo.AccessibleName = UiLang.Tr(capName); });
            }
        }

        void CheckAt(Control parent, DarkToggle box, string text, int x, int y, int width)
        {
            box.Text = UiLang.Tr(text);
            box.SetBounds(x, y, width, 30);
            parent.Controls.Add(box);
            if (parent != null && parent.FindForm() == this) BindText(box, text);
        }

        DarkButton ButtonAt(Control parent, string text, int x, int y, int width, int height, ButtonTone tone, ButtonGlyph glyph, Action action, bool alignLeft)
        {
            var button = new DarkButton
            {
                Text = UiLang.Tr(text),
                Tone = tone,
                Glyph = glyph,
                AlignLeft = alignLeft
            };
            button.SetBounds(x, y, width, height);
            button.Click += delegate { RunAction(action); };
            parent.Controls.Add(button);
            if (parent != null && parent.FindForm() == this) BindText(button, text);
            return button;
        }

        sealed class KeyCaptureForm : Form
        {
            readonly Icon ownerIcon;
            readonly Icon ownerSmallIcon;
            public string CapturedToken { get; private set; }

            public KeyCaptureForm(string actionLabel, Icon ownerIcon = null, Icon ownerSmallIcon = null)
            {
                this.ownerIcon = ownerIcon;
                this.ownerSmallIcon = ownerSmallIcon;
                Font = new Font("Microsoft YaHei UI", 9.5F);
                SuspendLayout();

                Text = UiLang.Tr("按键捕获");
                if (ownerIcon != null)
                {
                    Icon = ownerIcon;
                    ShowIcon = true;
                }
                ClientSize = new Size(440, 204);
                FormBorderStyle = FormBorderStyle.FixedDialog;
                MaximizeBox = false;
                MinimizeBox = false;
                StartPosition = FormStartPosition.CenterParent;
                BackColor = Theme.BgCanvas;
                ForeColor = Theme.InkPrimary;
                KeyPreview = true;
                DoubleBuffered = true;

                var card = new CardPanel
                {
                    OuterBackColor = Theme.BgCanvas,
                    FillColor = Theme.BgSurface,
                    BorderColor = Theme.AccentBorder,
                    CornerRadius = 10,
                    Bounds = new Rectangle(16, 14, 408, 176)
                };
                Controls.Add(card);

                var badge = new PillBadge
                {
                    Text = UiLang.Tr("等待输入"),
                    Font = new Font(Font.FontFamily, 8F, FontStyle.Bold),
                    PillBackColor = Theme.AccentSoft,
                    PillForeColor = Theme.Accent,
                    PillBorderColor = Theme.AccentBorder,
                    Bounds = new Rectangle(146, 16, 116, 22)
                };
                card.Controls.Add(badge);

                var title = new Label
                {
                    Text = UiLang.Format("正在为「{0}」捕获按键", "Capturing key for \"{0}\"", actionLabel),
                    Font = new Font(Font.FontFamily, 10.5F, FontStyle.Bold),
                    ForeColor = Theme.InkPrimary,
                    BackColor = Color.Transparent,
                    TextAlign = ContentAlignment.MiddleCenter,
                    AutoEllipsis = true,
                    Bounds = new Rectangle(18, 48, 372, 26)
                };
                card.Controls.Add(title);

                var hint = new Label
                {
                    Text = UiLang.Tr("请直接按下任意键盘按键（含 Esc）或点击鼠标按键；点下方按钮取消"),
                    Font = new Font(Font.FontFamily, 8.8F),
                    ForeColor = Theme.InkSecondary,
                    BackColor = Color.Transparent,
                    TextAlign = ContentAlignment.MiddleCenter,
                    Bounds = new Rectangle(18, 78, 372, 24)
                };
                card.Controls.Add(hint);

                var cancelBtn = new DarkButton
                {
                    Text = UiLang.Tr("取消"),
                    Tone = ButtonTone.Secondary,
                    Bounds = new Rectangle(148, 120, 112, 34)
                };
                cancelBtn.Click += delegate
                {
                    DialogResult = DialogResult.Cancel;
                    Close();
                };
                card.Controls.Add(cancelBtn);

                AutoScaleDimensions = new SizeF(96F, 96F);
                AutoScaleMode = AutoScaleMode.Dpi;
                ResumeLayout(false);
                PerformLayout();

                MouseEventHandler captureMouse = delegate(object sender, MouseEventArgs e)
                {
                    string token = MapMouseToken(e.Button);
                    if (!string.IsNullOrEmpty(token))
                    {
                        CapturedToken = token;
                        DialogResult = DialogResult.OK;
                        Close();
                    }
                };

                MouseDown += captureMouse;
                card.MouseDown += captureMouse;
                badge.MouseDown += captureMouse;
                title.MouseDown += captureMouse;
                hint.MouseDown += captureMouse;

                KeyDown += delegate(object sender, KeyEventArgs e)
                {
                    e.SuppressKeyPress = true;
                    string token = MapKeyToken(e.KeyCode);
                    if (!string.IsNullOrEmpty(token))
                    {
                        CapturedToken = token;
                        DialogResult = DialogResult.OK;
                        Close();
                    }
                };
            }

            protected override void OnHandleCreated(EventArgs e)
            {
                base.OnHandleCreated(e);
                NativeMethods.ApplyDarkTitleBar(Handle);
                NativeMethods.ApplyWindowIcons(Handle, ownerSmallIcon, ownerIcon);
            }

            protected override bool ProcessCmdKey(ref Message msg, Keys keyData)
            {
                Keys key = keyData & Keys.KeyCode;
                string token = MapKeyToken(key);
                if (!string.IsNullOrEmpty(token))
                {
                    CapturedToken = token;
                    DialogResult = DialogResult.OK;
                    Close();
                    return true;
                }
                return base.ProcessCmdKey(ref msg, keyData);
            }

            static string MapMouseToken(MouseButtons button)
            {
                if (button == MouseButtons.Left) return "MOUSE1";
                if (button == MouseButtons.Right) return "MOUSE2";
                if (button == MouseButtons.Middle) return "MOUSE3";
                if (button == MouseButtons.XButton1) return "MOUSE4";
                if (button == MouseButtons.XButton2) return "MOUSE5";
                return null;
            }

            static string MapKeyToken(Keys key)
            {
                if (key >= Keys.A && key <= Keys.Z) return key.ToString();
                if (key >= Keys.D0 && key <= Keys.D9) return ((char)('0' + (key - Keys.D0))).ToString();
                if (key >= Keys.NumPad0 && key <= Keys.NumPad9) return "NUM" + (key - Keys.NumPad0);
                if (key >= Keys.F1 && key <= Keys.F12) return key.ToString();
                switch (key)
                {
                    case Keys.Space: return "SPACE";
                    case Keys.Escape: return "ESC";
                    case Keys.Return: return "ENTER";
                    case Keys.Back: return "BACKSPACE";
                    case Keys.Tab: return "TAB";
                    case Keys.CapsLock: return "CAPSLOCK";
                    case Keys.ShiftKey:
                    case Keys.LShiftKey:
                    case Keys.RShiftKey: return "SHIFT";
                    case Keys.ControlKey:
                    case Keys.LControlKey:
                    case Keys.RControlKey: return "CTRL";
                    case Keys.Menu:
                    case Keys.LMenu:
                    case Keys.RMenu: return "ALT";
                    case Keys.Up: return "UP";
                    case Keys.Down: return "DOWN";
                    case Keys.Left: return "LEFT";
                    case Keys.Right: return "RIGHT";
                    case Keys.Add: return "NUMADD";
                    case Keys.Subtract: return "NUMSUBTRACT";
                    case Keys.Multiply: return "NUMMULTIPLY";
                    case Keys.Divide: return "NUMDIVIDE";
                    case Keys.Insert: return "INSERT";
                    case Keys.Delete: return "DELETE";
                    case Keys.Home: return "HOME";
                    case Keys.End: return "END";
                    case Keys.PageUp: return "PAGEUP";
                    case Keys.PageDown: return "PAGEDOWN";
                    default: return key.ToString().ToUpperInvariant();
                }
            }
        }

        // 只在首帧合成子窗口，避免逐个露出控件。之后恢复局部双缓冲，滚动不合成整个窗口。
        bool firstFrame = true;
        protected override CreateParams CreateParams
        {
            get
            {
                var cp = base.CreateParams;
                if (firstFrame) cp.ExStyle |= 0x02000000; // WS_EX_COMPOSITED
                return cp;
            }
        }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            ReflowWorkspace();
            Update();
            firstFrame = false;
            UpdateStyles();
            BeginBackgroundDependencyCheck();
        }

        protected override void OnLocationChanged(EventArgs e)
        {
            base.OnLocationChanged(e);
            DarkPopupList.FollowAnchor();
        }

        protected override void OnScroll(ScrollEventArgs se)
        {
            base.OnScroll(se);
            DarkPopupList.FollowAnchor();
        }

        protected override void OnLoad(EventArgs e)
        {
            base.OnLoad(e);
            CheckWorkArea(true);
            ReflowWorkspace();
        }

        static Icon LoadEmbeddedAppIcon(int preferredSize, bool allowFallbackExtract)
        {
            string exePath = typeof(MainWindow).Assembly.Location;
            Icon sized = NativeMethods.ExtractEmbeddedIcon(exePath, preferredSize);
            if (sized != null) return sized;
            if (!allowFallbackExtract) return null;
            try
            {
                if (!string.IsNullOrEmpty(exePath) && File.Exists(exePath))
                    return Icon.ExtractAssociatedIcon(exePath);
            }
            catch
            {
            }
            return null;
        }

        static Bitmap LoadEmbeddedEmblemBitmap(Icon fallbackIcon)
        {
            string exePath = typeof(MainWindow).Assembly.Location;
            foreach (int size in new[] { 256, 64, 48 })
            {
                using (Icon ic = NativeMethods.ExtractEmbeddedIcon(exePath, size))
                {
                    if (ic == null) continue;
                    try { return ic.ToBitmap(); }
                    catch { }
                }
            }
            if (fallbackIcon != null)
            {
                try { return fallbackIcon.ToBitmap(); }
                catch { }
            }
            return null;
        }

        static void DrawFallbackEmblem(Graphics g, Rectangle bounds)
        {
            int w = bounds.Width;
            int h = bounds.Height;
            if (w <= 4 || h <= 4) return;
            var box = new Rectangle(1, 1, w - 3, h - 3);
            int radius = Math.Max(6, (int)Math.Round(w * 0.21f));
            using (GraphicsPath gp = Theme.CreateRoundRect(box, radius))
            using (var bgGrad = new LinearGradientBrush(box, Color.FromArgb(21, 32, 50), Color.FromArgb(8, 12, 20), 45f))
            using (var rimPen = new Pen(Theme.AccentBorder, Math.Max(1.2f, w * 0.032f)))
            {
                g.FillPath(bgGrad, gp);
                g.DrawPath(rimPen, gp);
            }
            float pad = w * 0.24f;
            var arcRect = new RectangleF(pad - w * 0.02f, pad, w - pad * 2f, h - pad * 2f);
            using (var cGrad = new LinearGradientBrush(arcRect, Theme.Accent, Theme.AccentCyan, 50f))
            using (var cPen = new Pen(cGrad, Math.Max(2.5f, w * 0.125f)) { StartCap = LineCap.Round, EndCap = LineCap.Round })
            {
                g.DrawArc(cPen, arcRect, 48f, 264f);
            }
            float ecx = w * 0.56f;
            float ecy = h * 0.50f;
            float erx = w * 0.085f;
            float ery = h * 0.135f;
            var spark = new[]
            {
                new PointF(ecx, ecy - ery),
                new PointF(ecx + erx, ecy),
                new PointF(ecx, ecy + ery),
                new PointF(ecx - erx, ecy)
            };
            using (var sparkBrush = new SolidBrush(Color.FromArgb(228, 255, 248)))
                g.FillPolygon(sparkBrush, spark);
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                if (wheelFilter != null)
                {
                    Application.RemoveMessageFilter(wheelFilter);
                    wheelFilter = null;
                }
                DarkPopupList.CloseIfOpen();
                uiTickTimer.Stop();
                uiTickTimer.Dispose();
                hints.Dispose();
                fontTitle.Dispose();
                fontHeading.Dispose();
                fontBold.Dispose();
                fontSmall.Dispose();
                fontMicro.Dispose();
                if (appEmblemBitmap != null) appEmblemBitmap.Dispose();
                if (appSmallIcon != null) appSmallIcon.Dispose();
                if (appIcon != null) appIcon.Dispose();
            }
            base.Dispose(disposing);
        }
    }
}
