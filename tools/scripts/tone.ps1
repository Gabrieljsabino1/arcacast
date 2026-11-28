# Toca um tom senoidal em loop (para testar captura de áudio por processo).
# Uso: powershell -File tone.ps1 -Freq 440 -Seconds 8
param([double]$Freq = 440, [int]$Seconds = 8, [double]$Amp = 0.08)

$rate = 48000
$n = $rate * 2
$ms = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($ms)
$bw.Write([Text.Encoding]::ASCII.GetBytes("RIFF")); $bw.Write([int](36 + $n * 2))
$bw.Write([Text.Encoding]::ASCII.GetBytes("WAVEfmt ")); $bw.Write([int]16)
$bw.Write([int16]1); $bw.Write([int16]1); $bw.Write([int]$rate); $bw.Write([int]($rate * 2))
$bw.Write([int16]2); $bw.Write([int16]16)
$bw.Write([Text.Encoding]::ASCII.GetBytes("data")); $bw.Write([int]($n * 2))
for ($i = 0; $i -lt $n; $i++) {
    $bw.Write([int16]([math]::Sin(2 * [math]::PI * $Freq * $i / $rate) * 32767 * $Amp))
}
$bw.Flush(); $ms.Position = 0
$player = New-Object System.Media.SoundPlayer($ms)
$player.PlayLooping()
Start-Sleep -Seconds $Seconds
$player.Stop()
