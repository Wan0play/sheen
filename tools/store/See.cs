using System; using System.Text; using System.Runtime.InteropServices; using System.Drawing; using System.Drawing.Imaging; using System.IO; using System.Collections.Generic;
public class Quiet : System.Windows.Forms.Form {
  public Quiet() { FormBorderStyle = System.Windows.Forms.FormBorderStyle.None; ShowInTaskbar = false; StartPosition = System.Windows.Forms.FormStartPosition.Manual; Bounds = System.Windows.Forms.Screen.PrimaryScreen.Bounds; Text = ""; }
  protected override bool ShowWithoutActivation { get { return true; } }
  protected override System.Windows.Forms.CreateParams CreateParams { get { var c = base.CreateParams; c.ExStyle |= 0x08000080; return c; } }
  protected override void WndProc(ref System.Windows.Forms.Message m) { if (m.Msg == 0x46) { long o = m.LParam.ToInt64(); Marshal.WriteIntPtr(new IntPtr(o + IntPtr.Size), new IntPtr(1)); } base.WndProc(ref m); }
}
public static class S {
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern bool SystemParametersInfoW(uint a, uint b, string s, uint c);
  [DllImport("user32")] static extern bool ShowWindow(IntPtr h, int n);
  public static bool Wall(string f) { return SystemParametersInfoW(20, 0, f, 3); }
  [DllImport("user32")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32")] static extern void mouse_event(uint f, uint a, uint b, uint c, UIntPtr e);
  public static void Move(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(60); mouse_event(1, 1, 0, 0, UIntPtr.Zero); }
  public static void Click(int x, int y) { Move(x, y); System.Threading.Thread.Sleep(120); mouse_event(2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(4, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(150); }
  public static void ClickIn(IntPtr h, int x, int y) { R r; GetWindowRect(h, out r); Click(r.l + x, r.t + y); }
  public static string Picture() { var s = System.Windows.Forms.Screen.PrimaryScreen.Bounds; using (var b = new Bitmap(s.Width, s.Height, PixelFormat.Format24bppRgb)) { using (var g = Graphics.FromImage(b)) g.CopyFromScreen(0, 0, 0, 0, s.Size); using (var m = new MemoryStream()) { b.Save(m, ImageFormat.Png); return Convert.ToBase64String(m.ToArray()); } } }
  public static void HideConsoles() { EnumWindows((h, l) => { var c = Cls(h); if (IsWindowVisible(h) && (c == "CASCADIA_HOSTING_WINDOW_CLASS" || c == "ConsoleWindowClass")) ShowWindow(h, 0); return true; }, IntPtr.Zero); }
  public static void Keys(int[] k) { foreach (var x in k) { keybd_event((byte)x, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(40); } for (int i = k.Length - 1; i >= 0; i--) keybd_event((byte)k[i], 0, 2, UIntPtr.Zero); System.Threading.Thread.Sleep(80); }
  public static void Chord(byte a, byte b) { keybd_event(a, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(40); Key(b); keybd_event(a, 0, 2, UIntPtr.Zero); System.Threading.Thread.Sleep(60); }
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
      using (var c = new Bitmap(b, width, width * s.Height / s.Width)) using (var m = new MemoryStream()) { if (width < s.Width) c.Save(m, ImageFormat.Jpeg); else { var q = new EncoderParameters(1); q.Param[0] = new EncoderParameter(System.Drawing.Imaging.Encoder.Quality, 95L); foreach (var e in ImageCodecInfo.GetImageEncoders()) if (e.MimeType == "image/jpeg") b.Save(m, e, q); } return Convert.ToBase64String(m.ToArray()); } }
  }
}
