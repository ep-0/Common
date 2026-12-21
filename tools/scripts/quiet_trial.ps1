# Tries a release build without showing it: starts it twice on a hidden desktop with a throwaway library (CB_HOME; the
# person's own notes are not touched, and it may not start Ollama), closes it as a person would, and prints what its log
# warned of. Expected there: a font that is not installed, and "unable to get cursor position" (there is no mouse).
# -Keep goes on with the library of the last trial, to see an older one opened by a newer version.
param([string]$Exe,[switch]$Keep)
$root=Split-Path (Split-Path $PSScriptRoot); if(-not $Exe){$Exe="$root\target\release\common.exe"}
if(Get-Process cs2 -ErrorAction SilentlyContinue){"A game is running: nothing was started."; exit 3}
if(-not (Test-Path $Exe)){"Missing: $Exe (build it first: tools\scripts\cargo.ps1 `"build -p common --release`")"; exit 1}
$h="$root\target\trial"; if(-not $Keep -and (Test-Path $h)){Remove-Item -Recurse -Force $h}
if(-not $Keep){
New-Item -ItemType Directory -Force "$h\Roaming\Common\config","$h\essays" | Out-Null
$lib=($h+"\essays").Replace('\','\\')
[IO.File]::WriteAllText("$h\Roaming\Common\config\settings.json","{`"version`":1,`"library_dir`":`"$lib`",`"models`":{`"allow_spawn`":false}}")
[IO.File]::WriteAllText("$h\essays\On time.md","# On time`n`nWhat is it?`n")
New-Item -ItemType Directory -Force "$h\essays\Metaphysics\Time" | Out-Null
[IO.File]::WriteAllText("$h\essays\Metaphysics\Time\Duration.md","# Duration`n`nA lasting thing.`n")
}
$old=$env:CB_HOME; $env:CB_HOME=$h   # put back at the end: an app started from this window later must not open the trial
try{
Add-Type @'
using System; using System.Text; using System.Threading; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class D {
 [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct SI { public int cb; public string r; public string desk; public string title; public int x,y,w,hh,cx,cy,fill,flags; public short show,cbr; public IntPtr r2,i,o,e; }
 [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr p,t; public int pid,tid; }
 [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateDesktop(string n,IntPtr a,IntPtr b,int f,uint acc,IntPtr s);
 [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr d);
 [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d,CB c,IntPtr l); delegate bool CB(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcess(string a,string c,IntPtr pa,IntPtr ta,bool inh,uint f,IntPtr env,string dir,ref SI si,out PI pi);
 static IntPtr desk;
 public static int Start(string exe){ desk=CreateDesktop("CommonTrial",IntPtr.Zero,IntPtr.Zero,0,0x10000000,IntPtr.Zero); var si=new SI(); si.cb=Marshal.SizeOf(typeof(SI)); si.desk="CommonTrial"; PI pi; if(!CreateProcess(exe,null,IntPtr.Zero,IntPtr.Zero,false,0x4000,IntPtr.Zero,null,ref si,out pi)) return -Marshal.GetLastWin32Error(); return pi.pid; }
 public static string Windows(int pid,bool close){ var o=new List<string>(); var t=new Thread(()=>{ SetThreadDesktop(desk); EnumDesktopWindows(desk,(w,l)=>{ uint p; GetWindowThreadProcessId(w,out p); if(p==pid&&IsWindowVisible(w)){ var s=new StringBuilder(200); GetWindowText(w,s,200); o.Add(s.ToString()); if(close) PostMessage(w,0x10,IntPtr.Zero,IntPtr.Zero);} return true; },IntPtr.Zero); }); t.Start(); t.Join(); return string.Join(" | ",o); }
}
'@
foreach($n in 1,2){
  $id=[D]::Start($Exe); "start ${n}: pid $id"; if($id -le 0){break}; $p=Get-Process -Id $id; [void]$p.Handle; Start-Sleep 9
  "  alive=$(-not $p.HasExited) windows=[$([D]::Windows($id,$false))]"; [void][D]::Windows($id,$true)
  $ok=$p.WaitForExit(15000); "  closed=$ok code=$($p.ExitCode)"; if(-not $ok){Stop-Process -Id $id -Force -Confirm:$false; "  ended by id"} }
Get-ChildItem "$h\essays" -File -Recurse | ForEach-Object { "  essay: $($_.Name) $($_.Length)" }
Get-ChildItem "$h\Local\Common\data\logs" -ErrorAction SilentlyContinue | ForEach-Object { Select-String -Path $_.FullName -Pattern " WARN| ERROR|panic" | Select-Object -First 10 | ForEach-Object { $_.Line.Substring(0,[Math]::Min(220,$_.Line.Length)) } }
}finally{$env:CB_HOME=$old}
