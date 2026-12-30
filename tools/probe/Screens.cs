using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class S {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l,t,r,b; public override string ToString(){ return "("+l+","+t+" "+r+","+b+")"; } }
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] public struct MI { public int cb; public R mon, work; public int flags; [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string dev; }
  public delegate bool MP(IntPtr m, IntPtr dc, IntPtr r, IntPtr l); public delegate bool WP(IntPtr h, IntPtr l);
  [DllImport("user32")] static extern bool EnumDisplayMonitors(IntPtr a, IntPtr b, MP p, IntPtr l);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern bool GetMonitorInfoW(IntPtr m, ref MI i);
  [DllImport("shcore")] static extern int GetDpiForMonitor(IntPtr m, int k, out uint x, out uint y);
  [DllImport("user32")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32")] static extern bool EnumWindows(WP p, IntPtr l);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32")] static extern bool IsZoomed(IntPtr h);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32")] static extern int GetWindowLongW(IntPtr h, int i);
  [DllImport("user32")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("dwmapi")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out R r, int n);
  [DllImport("user32")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] public struct DM { [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string name; public short sv, dv, size, extra; public int fields, x, y, orient, fix; public short color, duplex, yres, tt, collate; [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string form; public short logpix; public int bpp, w, h, flags, hz, a, b, c, d, e, f, g, i; }
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int ChangeDisplaySettingsExW(string d, ref DM m, IntPtr h, int f, IntPtr l);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern bool EnumDisplaySettingsW(string d, int n, ref DM m);
  public static void Aware(){ SetProcessDpiAwarenessContext((IntPtr)(-4)); SetThreadDpiAwarenessContext((IntPtr)(-4)); }
  public static List<MI> All(){ SetThreadDpiAwarenessContext((IntPtr)(-4)); var o=new List<MI>(); EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, delegate(IntPtr m, IntPtr d, IntPtr r, IntPtr l){ var i=new MI(); i.cb=Marshal.SizeOf(typeof(MI)); GetMonitorInfoW(m, ref i); uint x,y; GetDpiForMonitor(m,0,out x,out y); i.flags|=(int)x<<8; o.Add(i); return true; }, IntPtr.Zero); return o; }
  static string Text(IntPtr h){ var s=new StringBuilder(200); GetWindowTextW(h,s,200); return s.ToString(); }
  static string Class(IntPtr h){ var s=new StringBuilder(200); GetClassNameW(h,s,200); return s.ToString(); }
  public static void Say(string what){ Console.WriteLine("== "+what);
    foreach (var m in All()) Console.WriteLine("  screen "+m.dev+" "+m.mon+" room "+m.work+" kept "+((m.work.t-m.mon.t))+"/"+(m.mon.b-m.work.b)+" dpi "+(m.flags>>8)+((m.flags&1)!=0?" main":""));
    EnumWindows(delegate(IntPtr h, IntPtr l){ var t=Text(h); if (t.StartsWith("try-")||Class(h).EndsWith("TrayWnd")) { if (t.StartsWith("try-") && !IsWindowVisible(h)) return true; R r,f; GetWindowRect(h,out r); DwmGetWindowAttribute(h,9,out f,16); Console.WriteLine("  window "+h+" '"+t+"' "+Class(h)+" "+r+" seen "+f+(IsZoomed(h)?" MAXIMISED":"")+(IsWindowVisible(h)?"":" hidden")+" style "+GetWindowLongW(h,-16).ToString("x8")); } return true; }, IntPtr.Zero); Console.Out.Flush(); }
  public static IntPtr Find(string t){ IntPtr o=IntPtr.Zero; EnumWindows(delegate(IntPtr h, IntPtr l){ if (Text(h)==t && IsWindowVisible(h)) { o=h; return false; } return true; }, IntPtr.Zero); return o; }
  [DllImport("user32")] static extern void keybd_event(byte k, byte s, int f, IntPtr e);
  public static void Keys(params int[] k){ foreach (var x in k) keybd_event((byte)x,0,x==0x27||x==0x5B?1:0,IntPtr.Zero); Array.Reverse(k); foreach (var x in k) keybd_event((byte)x,0,2|(x==0x27||x==0x5B?1:0),IntPtr.Zero); }
  [DllImport("ntdll")] public static extern int NtSuspendProcess(IntPtr h);
  [DllImport("ntdll")] public static extern int NtResumeProcess(IntPtr h);
  public static int Move(string dev, int x, int y, int w, int h){ var m=new DM(); m.size=(short)Marshal.SizeOf(typeof(DM)); EnumDisplaySettingsW(dev,-1,ref m); m.fields=0x20; m.x=x; m.y=y; if (w>0){ m.fields|=0x180000; m.w=w; m.h=h; } return ChangeDisplaySettingsExW(dev, ref m, IntPtr.Zero, 1, IntPtr.Zero); }
  // The scaling of a screen, in steps from the recommended one, as the Settings app sets it.
  [StructLayout(LayoutKind.Sequential)] struct LUID { public uint lo; public int hi; }
  [StructLayout(LayoutKind.Sequential)] struct SetDpi { public int type, size; public LUID ad; public uint id; public int rel; }
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct Src { public int type, size; public LUID ad; public uint id; [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string dev; }
  [DllImport("user32")] static extern int GetDisplayConfigBufferSizes(uint f, out uint p, out uint m);
  [DllImport("user32")] static extern int QueryDisplayConfig(uint f, ref uint p, IntPtr pa, ref uint m, IntPtr mo, IntPtr c);
  [DllImport("user32")] static extern int DisplayConfigSetDeviceInfo(ref SetDpi d);
  [DllImport("user32")] static extern int DisplayConfigGetDeviceInfo(ref Src d);
  public static int Scale(string dev, int steps){ uint p,m; GetDisplayConfigBufferSizes(2,out p,out m); var a=Marshal.AllocHGlobal((int)p*72); var b=Marshal.AllocHGlobal((int)m*64); QueryDisplayConfig(2,ref p,a,ref m,b,IntPtr.Zero);
    for (int i=0;i<p;i++){ var s=new Src{type=1,size=Marshal.SizeOf(typeof(Src))}; s.ad=(LUID)Marshal.PtrToStructure(a+i*72,typeof(LUID)); s.id=(uint)Marshal.ReadInt32(a+i*72+8); DisplayConfigGetDeviceInfo(ref s); if (s.dev==dev){ var d=new SetDpi{type=-4,size=24,ad=s.ad,id=s.id,rel=steps}; return DisplayConfigSetDeviceInfo(ref d);} } return -1; }
}
