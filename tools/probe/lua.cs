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
  public static string Run(string line){ IntPtr t,n,sid; if(!OpenProcessToken(Process.GetCurrentProcess().Handle,0xF01FF,out t)) return "open "+Marshal.GetLastWin32Error(); if(!CreateRestrictedToken(t,4,0,IntPtr.Zero,0,IntPtr.Zero,0,IntPtr.Zero,out n)) return "restrict "+Marshal.GetLastWin32Error(); ConvertStringSidToSid("S-1-16-8192",out sid); var a=new SA{sid=sid,attr=0x20}; if(!SetTokenInformation(n,25,ref a,Marshal.SizeOf(typeof(SA))+12)) return "level "+Marshal.GetLastWin32Error(); var s=new SI(); s.cb=Marshal.SizeOf(typeof(SI)); s.d="winsta0\\default"; PI p; return CreateProcessAsUser(n,null,line,IntPtr.Zero,IntPtr.Zero,false,0x10,IntPtr.Zero,"C:\\t",ref s,out p)?"started "+p.a:"process "+Marshal.GetLastWin32Error(); }
}
