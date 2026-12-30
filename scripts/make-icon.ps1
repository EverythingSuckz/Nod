param([string]$Out = (Join-Path $PSScriptRoot '..\crates\nod-app\assets\nod.ico'))
Add-Type -AssemblyName System.Drawing

function New-Colour([string]$hex, [double]$alpha = 1) {
    [System.Drawing.Color]::FromArgb([int](255 * $alpha), [System.Drawing.ColorTranslator]::FromHtml($hex))
}

function New-Gradient($from, $to, [string[]]$colours, [single[]]$stops) {
    $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush $from, $to, ([System.Drawing.Color]::White), ([System.Drawing.Color]::White)
    $blend = New-Object System.Drawing.Drawing2D.ColorBlend $stops.Count
    $blend.Colors = [System.Drawing.Color[]]($colours | ForEach-Object { New-Colour $_ })
    $blend.Positions = $stops
    $brush.InterpolationColors = $blend
    $brush.WrapMode = 'TileFlipXY'
    $brush
}

function New-Point([single]$x, [single]$y) { New-Object System.Drawing.PointF $x, $y }

# assets/logo.svg with round corners, in its 512 units. The face is larger where there are few pixels.
function New-IconPng([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.ScaleTransform($size / 512, $size / 512)

    $tile = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 234
    $tile.AddArc(0, 0, $d, $d, 180, 90)
    $tile.AddArc(512 - $d, 0, $d, $d, 270, 90)
    $tile.AddArc(512 - $d, 512 - $d, $d, $d, 0, 90)
    $tile.AddArc(0, 512 - $d, $d, $d, 90, 90)
    $tile.CloseFigure()
    $g.FillPath((New-Gradient (New-Point 0 0) (New-Point 512 512) '#4f61e6', '#2f3daa', '#1a2160' 0, 0.55, 1), $tile)

    $glow = New-Object System.Drawing.Drawing2D.GraphicsPath
    $glow.AddEllipse(143.4 - 409.6, 81.9 - 409.6, 819.2, 819.2)
    $light = New-Object System.Drawing.Drawing2D.PathGradientBrush $glow
    $light.CenterColor = New-Colour '#9aa9ff' 0.5
    $light.SurroundColors = [System.Drawing.Color[]]@(New-Colour '#9aa9ff' 0)
    $g.FillPath($light, $tile)

    $scale = if ($size -le 32) { 1.42 } elseif ($size -le 48) { 1.25 } else { 1.12 }
    $g.TranslateTransform(256, 256)
    $g.ScaleTransform($scale, $scale)
    $g.TranslateTransform(-262, -264)
    $eye = New-Object System.Drawing.Pen ([System.Drawing.Color]::White), 46
    $eye.StartCap = 'Round'; $eye.EndCap = 'Round'
    $g.DrawLine($eye, 191, 165, 191, 201)
    $g.DrawLine($eye, 331, 165, 331, 201)
    $tick = New-Object System.Drawing.Pen (New-Gradient (New-Point 150 370) (New-Point 380 230) '#ffffff', '#ffffff', '#7df0cd' 0, 0.45, 1), 46
    $tick.StartCap = 'Round'; $tick.EndCap = 'Round'; $tick.LineJoin = 'Round'
    $g.DrawLines($tick, [System.Drawing.PointF[]]@((New-Point 160 296), (New-Point 230 364), (New-Point 364 268)))

    $stream = New-Object System.IO.MemoryStream
    $bmp.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    , $stream.ToArray()
}

$sizes = 16, 24, 32, 48, 64, 128, 256
$images = $sizes | ForEach-Object { , (New-IconPng $_) }
$file = New-Object System.IO.MemoryStream
$writer = New-Object System.IO.BinaryWriter $file
$writer.Write([uint16]0); $writer.Write([uint16]1); $writer.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $dim = if ($sizes[$i] -ge 256) { 0 } else { $sizes[$i] }
    $writer.Write([byte]$dim); $writer.Write([byte]$dim); $writer.Write([byte]0); $writer.Write([byte]0)
    $writer.Write([uint16]1); $writer.Write([uint16]32)
    $writer.Write([uint32]$images[$i].Length); $writer.Write([uint32]$offset)
    $offset += $images[$i].Length
}
foreach ($image in $images) { $writer.Write($image) }
$writer.Flush()
[System.IO.File]::WriteAllBytes($Out, $file.ToArray())
[System.IO.File]::WriteAllBytes((Join-Path $PSScriptRoot '..\installer\logo.png'), $images[-1])
"wrote $Out ($($file.Length) bytes)"
