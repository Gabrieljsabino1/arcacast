# Gera as imagens do instalador NSIS (BMP 24 bits) com a identidade do ArcaCast.
#   sidebar.bmp  164x314  (telas de boas-vindas e de conclusao)
#   header.bmp   150x57   (cabecalho das telas internas)
# Uso: powershell -ExecutionPolicy Bypass -File make-images.ps1
# (Arquivo so com ASCII: o PowerShell 5.1 le .ps1 sem BOM como ANSI.)
param([int]$Scale = 1)

Add-Type -AssemblyName System.Drawing
$ErrorActionPreference = 'Stop'
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path

$bg     = [System.Drawing.Color]::FromArgb(14, 15, 17)
$fg     = [System.Drawing.Color]::FromArgb(232, 233, 236)
$dim    = [System.Drawing.Color]::FromArgb(144, 151, 161)
$faint  = [System.Drawing.Color]::FromArgb(70, 75, 84)
$orange = [System.Drawing.Color]::FromArgb(255, 85, 0)

function New-Canvas([int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.TextRenderingHint = 'AntiAliasGridFit'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.Clear($bg)
    return @($bmp, $g)
}

# Logo "A" do ArcaCast (mesmo desenho do icone, viewBox 512): triangulo vazado + barra + ponto laranja.
function Draw-Logo($g, [float]$x, [float]$y, [float]$size) {
    $k = $size / 512.0
    $pts = @(
        (New-Object System.Drawing.PointF(($x + 256*$k), ($y + 104*$k))),
        (New-Object System.Drawing.PointF(($x + 400*$k), ($y + 392*$k))),
        (New-Object System.Drawing.PointF(($x + 340*$k), ($y + 392*$k))),
        (New-Object System.Drawing.PointF(($x + 256*$k), ($y + 214*$k))),
        (New-Object System.Drawing.PointF(($x + 172*$k), ($y + 392*$k))),
        (New-Object System.Drawing.PointF(($x + 112*$k), ($y + 392*$k)))
    )
    $white = New-Object System.Drawing.SolidBrush($fg)
    $g.FillPolygon($white, $pts)
    $g.FillRectangle($white, ($x + 176*$k), ($y + 322*$k), (160*$k), (34*$k))
    $o = New-Object System.Drawing.SolidBrush($orange)
    $g.FillEllipse($o, ($x + 358*$k), ($y + 88*$k), (80*$k), (80*$k))
    $white.Dispose(); $o.Dispose()
}

function Draw-Glow($g, [float]$cx, [float]$cy, [float]$r, [int]$alpha) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $path.AddEllipse(($cx - $r), ($cy - $r), (2*$r), (2*$r))
    $brush = New-Object System.Drawing.Drawing2D.PathGradientBrush($path)
    $brush.CenterColor = [System.Drawing.Color]::FromArgb($alpha, 255, 85, 0)
    $brush.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 255, 85, 0))
    $g.FillPath($brush, $path)
    $brush.Dispose(); $path.Dispose()
}

function Draw-Dots($g, [int]$w, [int]$h, [int]$step) {
    $b = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 30, 33, 38))
    for ($yy = $step; $yy -lt $h; $yy += $step) {
        for ($xx = $step; $xx -lt $w; $xx += $step) { $g.FillRectangle($b, $xx, $yy, 1.2, 1.2) }
    }
    $b.Dispose()
}

$text = 'TELA E ' + [char]0x00C1 + 'UDIO EM GRUPO'

# ---------------------------------------------------------------- sidebar 164x314
$W = 164 * $Scale; $H = 314 * $Scale; $s = [float]$Scale
$c = New-Canvas $W $H; $bmp = $c[0]; $g = $c[1]
Draw-Dots $g $W $H ([int](12*$s))
Draw-Glow $g (82*$s) (104*$s) (96*$s) 70

# Malha P2P: nos em volta do logo ligados por linhas finas (a "sala").
$nodes = @(@(26,46), @(140,40), @(150,138), @(18,150), @(44,206), @(124,212))
$line = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 48, 52, 59), (1*$s))
$hot  = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(150, 255, 85, 0), (1*$s))
$center = @(82, 104)
for ($i = 0; $i -lt $nodes.Count; $i++) {
    $a = $nodes[$i]; $b2 = $nodes[($i + 1) % $nodes.Count]
    $g.DrawLine($line, ($a[0]*$s), ($a[1]*$s), ($b2[0]*$s), ($b2[1]*$s))
    $pen = if ($i % 2 -eq 0) { $hot } else { $line }
    $g.DrawLine($pen, ($a[0]*$s), ($a[1]*$s), ($center[0]*$s), ($center[1]*$s))
}
$nodeBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 60, 65, 74))
$hotBrush = New-Object System.Drawing.SolidBrush($orange)
for ($i = 0; $i -lt $nodes.Count; $i++) {
    $n = $nodes[$i]; $r = 3.2 * $s
    $br = if ($i % 2 -eq 0) { $hotBrush } else { $nodeBrush }
    $g.FillEllipse($br, ($n[0]*$s - $r), ($n[1]*$s - $r), (2*$r), (2*$r))
}

# Emblema: quadrado arredondado escuro com o "A".
$box = 76 * $s; $bx = 82*$s - $box/2; $by = 104*$s - $box/2
$rr = New-Object System.Drawing.Drawing2D.GraphicsPath
$rad = 18 * $s
$rr.AddArc($bx, $by, $rad, $rad, 180, 90); $rr.AddArc(($bx + $box - $rad), $by, $rad, $rad, 270, 90)
$rr.AddArc(($bx + $box - $rad), ($by + $box - $rad), $rad, $rad, 0, 90); $rr.AddArc($bx, ($by + $box - $rad), $rad, $rad, 90, 90)
$rr.CloseFigure()
$g.FillPath((New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 18, 19, 22))), $rr)
$g.DrawPath((New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 52, 57, 65), (1*$s))), $rr)
Draw-Logo $g ($bx + 4*$s) ($by + 2*$s) ($box - 8*$s)

$fmt = New-Object System.Drawing.StringFormat; $fmt.Alignment = 'Center'
$title = New-Object System.Drawing.Font('Segoe UI', (19*$s), [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
$g.DrawString('ArcaCast', $title, (New-Object System.Drawing.SolidBrush($fg)), (New-Object System.Drawing.RectangleF(0, (232*$s), $W, (30*$s))), $fmt)
$sub = New-Object System.Drawing.Font('Consolas', (8.5*$s), [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
$g.DrawString($text, $sub, (New-Object System.Drawing.SolidBrush($dim)), (New-Object System.Drawing.RectangleF(0, (260*$s), $W, (14*$s))), $fmt)
$g.FillRectangle((New-Object System.Drawing.SolidBrush($orange)), (62*$s), (282*$s), (40*$s), (2*$s))
$tiny = New-Object System.Drawing.Font('Consolas', (7.5*$s), [System.Drawing.FontStyle]::Regular, [System.Drawing.GraphicsUnit]::Pixel)
$g.DrawString('P2P  -  SEM SERVIDOR  -  SEM CONTA', $tiny, (New-Object System.Drawing.SolidBrush($faint)), (New-Object System.Drawing.RectangleF(0, (292*$s), $W, (12*$s))), $fmt)
$g.Dispose()
$bmp.Save((Join-Path $dir 'sidebar.bmp'), [System.Drawing.Imaging.ImageFormat]::Bmp)
$bmp.Dispose()

# ---------------------------------------------------------------- header 150x57
$W = 150 * $Scale; $H = 57 * $Scale
$c = New-Canvas $W $H; $bmp = $c[0]; $g = $c[1]
Draw-Dots $g $W $H ([int](10*$s))
Draw-Glow $g (30*$s) (28*$s) (40*$s) 60
Draw-Logo $g (8*$s) (6*$s) (44*$s)
$title = New-Object System.Drawing.Font('Segoe UI', (17*$s), [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
$g.DrawString('ArcaCast', $title, (New-Object System.Drawing.SolidBrush($fg)), (54*$s), (11*$s))
$sub = New-Object System.Drawing.Font('Consolas', (7*$s), [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
$g.DrawString('P2P  -  SALAS EM GRUPO', $sub, (New-Object System.Drawing.SolidBrush($dim)), (56*$s), (33*$s))
$g.FillRectangle((New-Object System.Drawing.SolidBrush($orange)), 0, ($H - 2*$s), $W, (2*$s))
$g.Dispose()
$bmp.Save((Join-Path $dir 'header.bmp'), [System.Drawing.Imaging.ImageFormat]::Bmp)
$bmp.Dispose()
Write-Output 'ok'
