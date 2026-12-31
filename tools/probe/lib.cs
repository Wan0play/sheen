using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Drawing; using System.Drawing.Imaging; using System.IO; using System.Threading;
public static class W {
  public delegate bool EP(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EP p, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, EP p, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder b, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder b, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, StringBuilder l, uint f, uint t, out IntPtr r);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, EntryPoint="SendMessageTimeoutW")] static extern IntPtr SendMessageTimeoutS(IntPtr h, uint m, IntPtr w, string l, uint f, uint t, out IntPtr r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int i);
  [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr h, out uint k, out byte a, out uint f);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] static extern void keybd_event(byte k, byte s, uint f, IntPtr e);
  [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr v);
  public struct R { public int l,t,r,b; }
  public static void Aware(){ SetProcessDpiAwarenessContext((IntPtr)(-4)); }
  public static string Class(IntPtr h){ var b=new StringBuilder(128); GetClassName(h,b,128); return b.ToString(); }
  public static string Title(IntPtr h){ var b=new StringBuilder(512); GetWindowText(h,b,512); return b.ToString(); }
  public static string Text(IntPtr h){ var b=new StringBuilder(1024); IntPtr r; SendMessageTimeout(h,0xD,(IntPtr)1024,b,2,1000,out r); return b.ToString(); }
  public static List<IntPtr> Tops(string cls){ var o=new List<IntPtr>(); EnumWindows((h,l)=>{ if((string.IsNullOrEmpty(cls)||Class(h)==cls)&&IsWindowVisible(h)) o.Add(h); return true;}, IntPtr.Zero); return o; }
  public static IntPtr WaitFor(string cls,int ms){ var end=DateTime.Now.AddMilliseconds(ms); while(DateTime.Now<end){ var v=Tops(cls); if(v.Count>0) return v[0]; Thread.Sleep(50);} return IntPtr.Zero; }
  public static string Say(IntPtr h){ uint k,f,p; byte a=255; bool lay=GetLayeredWindowAttributes(h,out k,out a,out f); GetWindowThreadProcessId(h,out p); R r; GetWindowRect(h,out r); return string.Format("{0:x} {1} '{2}' pid={3} alpha={4} vis={5} en={6} [{7},{8} {9}x{10}] fg={11}", (long)h, Class(h), Title(h), p, lay?a.ToString():"-", IsWindowVisible(h), IsWindowEnabled(h), r.l,r.t,r.r-r.l,r.b-r.t, GetForegroundWindow()==h); }
  public static string Tree(IntPtr h){ var s=new StringBuilder(); EnumChildWindows(h,(c,l)=>{ var n=Class(c); if(n=="Edit"||n=="Button"||n.StartsWith("Combo")||n=="FloatNotifySink"||n=="Static"||n=="ToolbarWindow32") s.AppendLine("    "+n+" id="+GetDlgCtrlID(c).ToString("x")+" vis="+IsWindowVisible(c)+" en="+IsWindowEnabled(c)+" '"+Text(c)+"'"); return true;}, IntPtr.Zero); return s.ToString(); }
  public static void Click(IntPtr h,int fromRight,int fromBottom){ R r; GetWindowRect(h,out r); double k=GetDpiForWindow(h)/96.0; SetForegroundWindow(h); Thread.Sleep(200); SetCursorPos(r.r-(int)(fromRight*k), r.b-(int)(fromBottom*k)); Thread.Sleep(150); mouse_event(2,0,0,0,IntPtr.Zero); Thread.Sleep(60); mouse_event(4,0,0,0,IntPtr.Zero); }
  public static void At(IntPtr h,int x,int y,int n){ R r; GetWindowRect(h,out r); double k=GetDpiForWindow(h)/96.0; SetForegroundWindow(h); Thread.Sleep(200); SetCursorPos(r.l+(int)(x*k), r.t+(int)(y*k)); Thread.Sleep(150); for(int i=0;i<n;i++){ mouse_event(2,0,0,0,IntPtr.Zero); Thread.Sleep(40); mouse_event(4,0,0,0,IntPtr.Zero); Thread.Sleep(60);} }
  [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr h);
  [DllImport("user32.dll")] static extern int SetWindowLong(IntPtr h,int i,int v); [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h,int i);
  [DllImport("user32.dll")] static extern bool SetLayeredWindowAttributes(IntPtr h, uint k, byte a, uint f);
  public static void Hide(IntPtr h){ SetWindowLong(h,-20,GetWindowLong(h,-20)|0x80000); SetLayeredWindowAttributes(h,0,0,2); }
  public static IntPtr NameEdit(IntPtr h){ var c=GetDlgItem(h,0x47c); IntPtr o=IntPtr.Zero; EnumChildWindows(c==IntPtr.Zero?h:c,(x,l)=>{ if(Class(x)=="Edit"&&IsWindowVisible(x)&&(c!=IntPtr.Zero||Class(GetParent(GetParent(x)))=="FloatNotifySink")){ o=x; return false;} return true;},IntPtr.Zero); return o; }
  static void S(IntPtr h,uint m,long w,long l){ IntPtr r; SendMessageTimeout(h,m,(IntPtr)w,(IntPtr)l,2,2000,out r); }
  [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW")] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  static void T(IntPtr h,uint m,long w,string t){ IntPtr r; SendMessageTimeoutS(h,m,(IntPtr)w,t,2,2000,out r); }
  public static string Way(IntPtr d,string way,string text){ var e=NameEdit(d); if(e==IntPtr.Zero) return "no edit"; var cb=GetParent(e); var sink=GetParent(cb); int id=GetDlgCtrlID(cb);
    switch(way){
      case "settext": T(e,0xC,0,text); break;
      case "replace": S(e,0xB1,0,-1); T(e,0xC2,1,text); break;
      case "settext+change": T(e,0xC,0,text); S(sink,0x111,(5<<16)|id,(long)cb); break;
      case "settext+update+change": T(e,0xC,0,text); S(sink,0x111,(6<<16)|id,(long)cb); S(sink,0x111,(5<<16)|id,(long)cb); break;
      case "settext+killfocus": T(e,0xC,0,text); S(sink,0x111,(4<<16)|id,(long)cb); break;
      case "settext+modify": T(e,0xC,0,text); S(e,0xB9,1,0); break;
      case "combo": T(cb,0xC,0,text); break;
      case "chars": S(e,0xB1,0,-1); foreach(char c in text) S(e,0x102,c,1); break;
      case "focus+settext": S(e,7,0,0); T(e,0xC,0,text); S(e,8,0,0); break;
    }
    var now=Text(e); PostMessage(d,0x111,(IntPtr)1,GetDlgItem(d,1)); return now; }
  public static void Put(IntPtr d,string text){ var e=NameEdit(d); S(e,0xB1,0,-1); T(e,0xC2,1,text); }
  public static void Ok(IntPtr d){ PostMessage(d,0x111,(IntPtr)1,GetDlgItem(d,1)); }
  public static IntPtr Kinds(IntPtr h){ var o=GetDlgItem(h,0x470); if(o!=IntPtr.Zero) return o; EnumChildWindows(h,(x,l)=>{ if(Class(x)=="ComboBox"&&IsWindowVisible(x)&&Class(GetParent(x))=="FloatNotifySink"){ bool ed=false; EnumChildWindows(x,(y,m)=>{ if(Class(y)=="Edit") ed=true; return true;},IntPtr.Zero); if(!ed){ o=x; return false;} } return true;},IntPtr.Zero); return o; }
  public static void Kind(IntPtr d,int n){ var c=Kinds(d); S(c,0x14E,n,0); var p=GetParent(c); S(p,0x111,(1<<16)|GetDlgCtrlID(c),(long)c); }
  public static void KindWay(IntPtr d,int n,string way){ var c=Kinds(d); var p=GetParent(c); int id=GetDlgCtrlID(c); System.Action<int> say=code=>S(p,0x111,(code<<16)|id,(long)c);
    if(way=="endok"){ S(c,0x14E,n,0); say(9); say(1); } if(way=="all"){ say(7); S(c,0x14E,n,0); say(9); say(1); say(8); } if(way=="keys"){ for(int i=0;i<n;i++){ S(c,0x100,0x28,0x1500001); S(c,0x101,0x28,0xC1500001); } } if(way=="focus keys"){ S(c,7,0,0); for(int i=0;i<n;i++){ S(c,0x100,0x28,0x1500001); } S(c,8,0,0); } if(way=="open keys enter"){ S(c,0x14F,1,0); for(int i=0;i<n;i++) S(c,0x100,0x28,0x1500001); S(c,0x100,0x0D,0x1C0001); S(c,0x14F,0,0); } }
  public static string Field(IntPtr d){ return Text(NameEdit(d)); }
  public static string Addr(IntPtr d){ string o=""; EnumChildWindows(d,(x,l)=>{ if(Class(x)=="ToolbarWindow32"&&GetDlgCtrlID(x)==0x3e9) o=Title(x); return true;},IntPtr.Zero); return o; }
  public static void Spot(int x,int y){ SetCursorPos(x,y); Thread.Sleep(250); mouse_event(2,0,0,0,IntPtr.Zero); Thread.Sleep(60); mouse_event(4,0,0,0,IntPtr.Zero); }
  public static void Key(byte k){ keybd_event(k,0,0,IntPtr.Zero); Thread.Sleep(40); keybd_event(k,0,2,IntPtr.Zero); }
  public static void Shot(string f){ var b=System.Windows.Forms.Screen.PrimaryScreen.Bounds; using(var i=new Bitmap(b.Width,b.Height)) { using(var g=Graphics.FromImage(i)) g.CopyFromScreen(b.Location,Point.Empty,b.Size); var j=new Bitmap(i,new Size(b.Width*5/8,b.Height*5/8)); var c=Array.Find(ImageCodecInfo.GetImageEncoders(),x=>x.MimeType=="image/jpeg"); var p=new EncoderParameters(1); p.Param[0]=new EncoderParameter(System.Drawing.Imaging.Encoder.Quality,45L); j.Save(f,c,p);} }
}
