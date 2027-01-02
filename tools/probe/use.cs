using System; using System.Text; using System.Runtime.InteropServices; using System.Diagnostics; using System.Collections.Generic;
public static class U {
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] public static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr x, uint c, uint f, IntPtr t);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  [DllImport("ntdll.dll")] static extern int NtQueryInformationFile(IntPtr h, long[] io, byte[] b, int l, int c);
  [DllImport("ntdll.dll")] static extern int NtQuerySystemInformation(int c, IntPtr b, int l, out int r);
  [DllImport("ntdll.dll")] static extern int NtCreatePagingFile(ref US n, ref long min, ref long max, uint p);
  [DllImport("advapi32.dll")] static extern bool OpenProcessToken(IntPtr p, uint a, out IntPtr t);
  [DllImport("advapi32.dll", CharSet=CharSet.Unicode)] static extern bool LookupPrivilegeValue(string s, string n, out long l);
  [StructLayout(LayoutKind.Sequential, Pack=4)] struct TP { public int n; public long l; public int a; }
  [DllImport("advapi32.dll")] static extern bool AdjustTokenPrivileges(IntPtr t, bool d, ref TP n, int l, IntPtr p, IntPtr r);
  [StructLayout(LayoutKind.Sequential)] struct US { public ushort l, m; public IntPtr b; }
  delegate bool EP(IntPtr c, IntPtr i, IntPtr n);
  [DllImport("kernel32.dll", EntryPoint="K32EnumPageFilesW")] static extern bool EnumPageFiles(EP p, IntPtr c);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern uint QueryDosDevice(string d, StringBuilder b, int n);
  public static string Who(string path, uint flags, uint access){ var h=CreateFile(path,access,7,IntPtr.Zero,3,flags,IntPtr.Zero); if(h==(IntPtr)(-1)) return "no open "+Marshal.GetLastWin32Error(); var b=new byte[65536]; int s=NtQueryInformationFile(h,new long[2],b,b.Length,47); CloseHandle(h); if(s<0) return "status "+s.ToString("x"); int n=BitConverter.ToInt32(b,0); var o=new List<string>(); for(int i=0;i<n;i++){ long p=BitConverter.ToInt64(b,8+i*8); string m="?"; try{ m=Process.GetProcessById((int)p).ProcessName; }catch{} o.Add(p+"="+m); } return n+": "+string.Join(", ",o); }
  public static string Pages(){ var o=new List<string>(); EnumPageFiles((c,i,n)=>{ o.Add(Marshal.PtrToStringUni(n)); return true; },IntPtr.Zero); var d=new StringBuilder(300); QueryDosDevice("V:",d,300); return string.Join(" ; ",o)+"   V: is "+d; }
  public static string Page(string path){ IntPtr t; OpenProcessToken(Process.GetCurrentProcess().Handle,0x28,out t); var p=new TP{n=1,a=2}; LookupPrivilegeValue(null,"SeCreatePagefilePrivilege",out p.l); AdjustTokenPrivileges(t,false,ref p,0,IntPtr.Zero,IntPtr.Zero); var s="\\??\\"+path; var u=new US{l=(ushort)(s.Length*2),m=(ushort)(s.Length*2+2),b=Marshal.StringToHGlobalUni(s)}; long a=16<<20,b2=16<<20; return NtCreatePagingFile(ref u,ref a,ref b2,0).ToString("x"); }
}
