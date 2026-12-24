param($Out)
# A window of color patches for color checks of a stream (W-20, scripts/live/color_probe_check.py), 4 x 3 of 120 x 120
# client pixels in the order of the check's PATCHES. It closes when the check writes stop.txt or at its deadline.
$ErrorActionPreference = 'Stop'
try {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $form = New-Object Windows.Forms.Form
    $form.Text = '@TITLE@'
    $form.FormBorderStyle = 'FixedSingle'
    $form.MaximizeBox = $false
    $form.StartPosition = 'Manual'
    $form.Location = New-Object Drawing.Point(200, 200)
    $form.ClientSize = New-Object Drawing.Size(480, 360)
    $index = 0
    foreach ($patch in '@PATCHES@'.Split(';')) {
        $rgb = $patch.Split(',') | ForEach-Object { [int]$_ }
        $panel = New-Object Windows.Forms.Panel
        $panel.Bounds = New-Object Drawing.Rectangle((($index % 4) * 120), ([math]::Floor($index / 4) * 120), 120, 120)
        $panel.BackColor = [Drawing.Color]::FromArgb($rgb[0], $rgb[1], $rgb[2])
        $form.Controls.Add($panel)
        $index++
    }
    $end = (Get-Date).AddSeconds(@DEADLINE@)
    $timer = New-Object Windows.Forms.Timer
    $timer.Interval = 300
    $timer.Add_Tick({ if ((Test-Path (Join-Path $Out 'stop.txt')) -or (Get-Date) -gt $end) { $form.Close() } })
    $timer.Start()
    $form.Add_Shown({ Set-Content -Path (Join-Path $Out 'ready.txt') -Value ([int64]$form.Handle) })
    [Windows.Forms.Application]::Run($form)
} catch {
    ($_ | Out-String) | Set-Content -Path (Join-Path $Out 'error.txt')
}
Set-Content -Path (Join-Path $Out 'exited.txt') -Value 'x'
