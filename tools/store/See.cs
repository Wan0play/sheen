using System; using System.Text; using System.Runtime.InteropServices; using System.Drawing; using System.Drawing.Imaging; using System.IO; using System.Collections.Generic;
public static class S {
  delegate bool E(IntPtr h, IntPtr l);
  [DllImport("user32")] static extern bool EnumWindows(E e, IntPtr l);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder b, int n);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32")] static extern bool SystemParametersInfoW(uint a, uint b, out R r, uint c);
  [DllImport("user32")] static extern void keybd_event(byte k, byte s, uint f, UIntPtr x);
  [DllImport("user32")] public static extern bool SetProcessDPIAware();
  [DllImport("kernel32")] static extern IntPtr OpenProcess(uint a, bool i, uint p);
  [DllImport("kernel32", CharSet=CharSet.Unicode)] static extern int GetPackageFamilyName(IntPtr p, ref uint n, StringBuilder b);
  struct R { public int l, t, r, b; public override string ToString() { return l+","+t+" "+(r-l)+"x"+(b-t); } }
  static string Cls(IntPtr h) { var b = new StringBuilder(200); GetClassNameW(h, b, 200); return b.ToString(); }
  static uint Pid(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
  public static string Taskbar() {
    var a = new List<string>(); var ex = new HashSet<uint>(); foreach (var p in System.Diagnostics.Process.GetProcessesByName("explorer")) ex.Add((uint)p.Id);
    EnumWindows((h, l) => { if (Cls(h) == "Shell_TrayWnd" && ex.Contains(Pid(h))) { R r; GetWindowRect(h, out r); a.Add((IsWindowVisible(h) ? "SHOWN " : "hidden ") + r); } return true; }, IntPtr.Zero);
    R w; SystemParametersInfoW(48, 0, out w, 0); return (a.Count == 0 ? "NO TASKBAR" : string.Join(" ", a.ToArray())) + " | work area " + w;
  }
  public static string Ours() {
    var a = new List<string>(); var me = new HashSet<uint>(); foreach (var p in System.Diagnostics.Process.GetProcessesByName("sheen")) me.Add((uint)p.Id);
    EnumWindows((h, l) => { if (me.Contains(Pid(h)) && IsWindowVisible(h)) { R r; GetWindowRect(h, out r); a.Add(Cls(h) + " " + r); } return true; }, IntPtr.Zero);
    return me.Count + " processes; " + string.Join("; ", a.ToArray());
  }
  public static string Family(int pid) { uint n = 300; var b = new StringBuilder(300); var h = OpenProcess(0x1000, false, (uint)pid); if (h == IntPtr.Zero) return "?"; int e = GetPackageFamilyName(h, ref n, b); return e == 0 ? b.ToString() : "none"; }
  public static void Key(byte k) { keybd_event(k, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(40); keybd_event(k, 0, 2, UIntPtr.Zero); System.Threading.Thread.Sleep(60); }
  public static string Shot(int width) {
    var s = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
    using (var b = new Bitmap(s.Width, s.Height)) { using (var g = Graphics.FromImage(b)) g.CopyFromScreen(0, 0, 0, 0, s.Size);
      using (var c = new Bitmap(b, width, width * s.Height / s.Width)) using (var m = new MemoryStream()) { c.Save(m, ImageFormat.Jpeg); return Convert.ToBase64String(m.ToArray()); } }
  }
}
