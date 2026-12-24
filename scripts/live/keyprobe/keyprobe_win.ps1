param($Out)
# Compiles KeyProbe.cs (spliced in below by the harness, scripts/testlib/keyprobe.py) and runs the probe window until it is
# closed, told to stop, or its deadline passes. $Out is the folder DesktopTask gave; the probe writes its files there.
$ErrorActionPreference = 'Stop'
$src = @'
@SOURCE@
'@
try {
    Add-Type -TypeDefinition $src -ReferencedAssemblies System.Windows.Forms, System.Drawing
    [DeskMeltKeyProbe.Program]::Run($Out, '@TITLE@', @DEADLINE@, '@LAYOUT@')
} catch {
    ($_ | Out-String) | Set-Content -Path (Join-Path $Out 'error.txt')
}
Set-Content -Path (Join-Path $Out 'exited.txt') -Value 'x'
