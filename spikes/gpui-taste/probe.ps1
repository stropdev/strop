# Run from the native spike directory. Only query/capture the spike's HWND.
param([Parameter(Mandatory=$true)][int]$ProcessId, [string]$Png = 'grid.png')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class TasteWindow {
 [StructLayout(LayoutKind.Sequential)] public struct Rect { public int left,top,right,bottom; }
 [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
 [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr mode);
}
'@
$p = Get-Process -Id $ProcessId
if ($p.ProcessName -ne 'gpui-taste' -or $p.MainWindowTitle -notlike 'GPUI taste*') { throw 'Not the spike window' }
$hwnd = $p.MainWindowHandle
$previous = [TasteWindow]::SetThreadDpiAwarenessContext([intptr](-4))
try {
 $r = New-Object TasteWindow+Rect
 if (![TasteWindow]::GetClientRect($hwnd, [ref]$r)) { throw 'GetClientRect failed' }
 $img = New-Object Drawing.Bitmap $r.right, $r.bottom
 $g = [Drawing.Graphics]::FromImage($img); $dc = $g.GetHdc()
 try { if (![TasteWindow]::PrintWindow($hwnd,$dc,3)) { throw 'PrintWindow failed' } } finally { $g.ReleaseHdc($dc); $g.Dispose() }
 $img.Save([IO.Path]::GetFullPath($Png), [Drawing.Imaging.ImageFormat]::Png); $img.Dispose()
} finally { [void][TasteWindow]::SetThreadDpiAwarenessContext($previous) }
$root = [Windows.Automation.AutomationElement]::FromHandle($hwnd)
$cond = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::NameProperty), 'Strop taste grid'
foreach ($attempt in 1..10) {
 $node = $root.FindFirst([Windows.Automation.TreeScope]::Descendants,$cond)
 if ($node) { $node.Current | Select-Object Name,LocalizedControlType,FrameworkId,IsKeyboardFocusable; return }
 Start-Sleep -Milliseconds 200
}
throw 'UIA did not return the named descendant'
