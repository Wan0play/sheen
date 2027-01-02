using System; using System.Text; using System.Runtime.InteropServices; using System.Threading; using System.Windows.Forms;
public static class D {
  [DllImport("shell32.dll")] public static extern uint SHFormatDrive(IntPtr h, uint d, uint id, uint o);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool GetVolumeInformation(string r, StringBuilder n, int ns, out uint s, out uint m, out uint f, StringBuilder fs, int fl);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool GetVolumeNameForVolumeMountPoint(string r, StringBuilder n, int ns);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern uint GetDriveType(string r);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr x, uint c, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool DeviceIoControl(IntPtr h, uint c, byte[] i, int il, byte[] o, int ol, out int n, IntPtr ov);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  public static string Facts(string l){ var n=new StringBuilder(64); var fs=new StringBuilder(64); var g=new StringBuilder(64); uint s,m,f; bool a=GetVolumeInformation(l+":\\",n,64,out s,out m,out f,fs,64); int e=a?0:Marshal.GetLastWin32Error(); bool b=GetVolumeNameForVolumeMountPoint(l+":\\",g,64); int e2=b?0:Marshal.GetLastWin32Error();
    string dev="no open"; var h=CreateFile("\\\\.\\"+l+":",0,3,IntPtr.Zero,3,0,IntPtr.Zero); if(h!=(IntPtr)(-1)){ var i=new byte[12]; var o=new byte[1024]; int got; if(DeviceIoControl(h,0x2D1400,i,12,o,1024,out got,IntPtr.Zero)){ Func<int,string> t=at=>{ int p=BitConverter.ToInt32(o,at); if(p==0) return ""; int q=p; while(o[q]!=0) q++; return Encoding.ASCII.GetString(o,p,q-p).Trim(); }; dev="vendor='"+t(12)+"' product='"+t(16)+"' bus="+BitConverter.ToInt32(o,28)+" removable="+o[10]; } else dev="no answer "+Marshal.GetLastWin32Error(); int z; bool there=DeviceIoControl(h,0x2D0800,null,0,null,0,out z,IntPtr.Zero); dev+=" media="+(there?"yes":Marshal.GetLastWin32Error().ToString()); CloseHandle(h); }
    return string.Format("{0}: type={1} label='{2}' fs={3} err={4} serial={5:x} guid='{6}' err={7} {8}",l,GetDriveType(l+":\\"),n,fs,e,s,g,e2,dev); }
  public static Form F; public static uint R=77; 
  public static void Open(string l,bool owner,uint opt){ R=77; var t=new Thread(()=>{ if(owner){ F=new Form(); F.Text="Owner"; F.Width=700; F.Height=420; F.Show(); } R=SHFormatDrive(owner?F.Handle:IntPtr.Zero,(uint)(l[0]-'A'),0xFFFF,opt); if(owner) F.Close(); }); t.SetApartmentState(ApartmentState.STA); t.IsBackground=true; t.Start(); }
}
