# Janela de padrão de teste animado (alvo de captura sem conteúdo pessoal).
# Uso: powershell -File test-pattern.ps1 -Seconds 20
param([int]$Seconds = 20)

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = "ArcaCast Test Pattern"
$form.ClientSize = New-Object System.Drawing.Size(1280, 720)
$form.StartPosition = "CenterScreen"
$form.BackColor = [System.Drawing.Color]::FromArgb(14, 15, 17)
$form.TopMost = $true
$prop = $form.GetType().GetProperty("DoubleBuffered", [Reflection.BindingFlags]"Instance,NonPublic")
$prop.SetValue($form, $true, $null)

$script:frame = 0
$font = New-Object System.Drawing.Font("Consolas", 48, [System.Drawing.FontStyle]::Bold)
$orange = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 85, 0))
$white = [System.Drawing.Brushes]::White
$bars = @([System.Drawing.Color]::White, [System.Drawing.Color]::Yellow, [System.Drawing.Color]::Cyan,
          [System.Drawing.Color]::Lime, [System.Drawing.Color]::Magenta, [System.Drawing.Color]::Red,
          [System.Drawing.Color]::Blue)

$form.Add_Paint({
    param($s, $e)
    $g = $e.Graphics
    $w = $form.ClientSize.Width; $h = $form.ClientSize.Height
    $bw = [int]($w / $bars.Count)
    for ($i = 0; $i -lt $bars.Count; $i++) {
        $b = New-Object System.Drawing.SolidBrush($bars[$i]); $g.FillRectangle($b, $i * $bw, 0, $bw, [int]($h / 3)); $b.Dispose()
    }
    $x = ($script:frame * 12) % ($w - 120)
    $g.FillRectangle($orange, $x, [int]($h / 2), 120, 120)
    $g.DrawString(("ARCACAST  frame {0:D6}" -f $script:frame), $font, $white, 40, $h - 120)
})

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 15
$timer.Add_Tick({ $script:frame++; $form.Invalidate() })
$timer.Start()

$closer = New-Object System.Windows.Forms.Timer
$closer.Interval = $Seconds * 1000
$closer.Add_Tick({ $form.Close() })
$closer.Start()

[System.Windows.Forms.Application]::Run($form)
