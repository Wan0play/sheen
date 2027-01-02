using System; using System.Text; using System.Runtime.InteropServices; using System.Diagnostics; using System.Collections.Generic; using System.Threading;
public static class H {
  [DllImport("ntdll.dll")] static extern int NtQuerySystemInformation(int c, IntPtr b, int l, out int r);
  [DllImport("ntdll.dll")] static extern int NtQueryObject(IntPtr h, int c, IntPtr b, int l, out int r);
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint a, bool i, int p);
  [DllImport("kernel32.dll")] static extern bool DuplicateHandle(IntPtr p, IntPtr h, IntPtr q, out IntPtr o, uint a, bool i, uint f);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
  [DllImport("kernel32.dll")] static extern uint GetFileType(IntPtr h);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern uint QueryDosDevice(string d, StringBuilder b, int n);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr x, uint c, uint f, IntPtr t);
  public static string[] List(string letter){
    var d=new StringBuilder(300); QueryDosDevice(letter+":",d,300); string dev=d.ToString();
    var mine=CreateFile("C:\\Windows",0,7,IntPtr.Zero,3,0x02000000,IntPtr.Zero);
    int n=1<<24,r; IntPtr b=IntPtr.Zero; for(;;){ b=Marshal.AllocHGlobal(n); int s=NtQuerySystemInformation(64,b,n,out r); if(s==0) break; Marshal.FreeHGlobal(b); n*=2; if(n>1<<28) return new[]{"status "+s.ToString("x")}; }
    long c=Marshal.ReadInt64(b); int me=Process.GetCurrentProcess().Id; ushort type=0;
    for(long i=0;i<c;i++){ var e=new IntPtr(b.ToInt64()+16+i*40); if(Marshal.ReadInt64(e,8)==me && Marshal.ReadInt64(e,16)==mine.ToInt64()) type=(ushort)Marshal.ReadInt16(e,30); }
    var o=new List<string>(); int shut=0; var ps=new Dictionary<int,IntPtr>();
    var t=new Thread(()=>{ for(long i=0;i<c;i++){ var e=new IntPtr(b.ToInt64()+16+i*40); if((ushort)Marshal.ReadInt16(e,30)!=type) continue; int p=(int)Marshal.ReadInt64(e,8); uint acc=(uint)Marshal.ReadInt32(e,24); if(acc==0x12019f||acc==0x1a019f||acc==0x120189) continue;
      IntPtr h; if(!ps.TryGetValue(p,out h)) ps[p]=h=OpenProcess(0x40,false,p); if(h==IntPtr.Zero){ shut++; continue; }
      IntPtr q; if(!DuplicateHandle(h,new IntPtr(Marshal.ReadInt64(e,16)),GetCurrentProcess(),out q,0,false,2)) continue;
      if(GetFileType(q)==1){ var m=Marshal.AllocHGlobal(4096); int x; if(NtQueryObject(q,1,m,4096,out x)==0){ int l=Marshal.ReadInt16(m)/2; var s=l>0?Marshal.PtrToStringUni(Marshal.ReadIntPtr(m,8),l):""; if(s==dev||s.StartsWith(dev+"\\")){ string w="?"; try{ w=Process.GetProcessById(p).ProcessName; }catch{} lock(o) o.Add(w+" "+p+" '"+s.Substring(dev.Length)+"' access "+acc.ToString("x")); } } Marshal.FreeHGlobal(m); }
      CloseHandle(q); } }); t.IsBackground=true; t.Start(); bool done=t.Join(8000); CloseHandle(mine);
    lock(o){ o.Insert(0,dev+" type "+type+" done "+done+" not readable "+shut); return o.ToArray(); }
  }
}
