using System; using System.Runtime.InteropServices; using System.Diagnostics;
public static class L {
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool OpenProcessToken(IntPtr p, uint a, out IntPtr t);
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool CreateRestrictedToken(IntPtr t, uint f, uint a, IntPtr b, uint c, IntPtr d, uint e, IntPtr g, out IntPtr n);
  [DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool ConvertStringSidToSid(string s, out IntPtr p);
  [StructLayout(LayoutKind.Sequential)] struct SA { public IntPtr sid; public uint attr; }
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool SetTokenInformation(IntPtr t, int c, ref SA v, int l);
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct SI { public int cb; public string r,d,t; public int x,y,w,h,cx,cy,f,fl; public short s,c2; public IntPtr r2,i,o,e; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr p,t; public int a,b; }
  [DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool CreateProcessAsUser(IntPtr t, string a, string c, IntPtr x, IntPtr y, bool i, uint f, IntPtr e, string d, ref SI s, out PI p);
  // What Windows gives somebody who signed in: an administrator without the rights of one.
  public static string Run(string line){ IntPtr t,n,sid; if(!OpenProcessToken(Process.GetCurrentProcess().Handle,0xF01FF,out t)) return "open "+Marshal.GetLastWin32Error(); if(!CreateRestrictedToken(t,4,0,IntPtr.Zero,0,IntPtr.Zero,0,IntPtr.Zero,out n)) return "restrict "+Marshal.GetLastWin32Error(); ConvertStringSidToSid("S-1-16-8192",out sid); var a=new SA{sid=sid,attr=0x20}; if(!SetTokenInformation(n,25,ref a,Marshal.SizeOf(typeof(SA))+12)) return "level "+Marshal.GetLastWin32Error(); var s=new SI(); s.cb=Marshal.SizeOf(typeof(SI)); s.d="winsta0\\default"; PI p; if(!CreateProcessAsUser(n,null,line,IntPtr.Zero,IntPtr.Zero,false,0x10,IntPtr.Zero,"C:\\Windows",ref s,out p)) return "process "+Marshal.GetLastWin32Error(); WaitForSingleObject(p.p,45000); uint x; GetExitCodeProcess(p.p,out x); return "started "+p.a+" ended with "+x.ToString("x"); }
  [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr h,uint ms); [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr h,out uint x);
  [DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(string s,uint r,out IntPtr d,IntPtr n); [DllImport("user32.dll", SetLastError=true)] static extern bool SetUserObjectSecurity(IntPtr h,ref int i,IntPtr d); [DllImport("user32.dll")] static extern IntPtr GetProcessWindowStation(); [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(uint t); [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  // Everybody may use the screen of this throwaway machine.
  public static void Desk(){ IntPtr d; int i=0x14; ConvertStringSecurityDescriptorToSecurityDescriptor("D:(A;OICI;GA;;;WD)(A;OICI;GA;;;AC)S:(ML;OICI;NW;;;LW)",1,out d,IntPtr.Zero); SetUserObjectSecurity(GetProcessWindowStation(),ref i,d); SetUserObjectSecurity(GetThreadDesktop(GetCurrentThreadId()),ref i,d); }
}
