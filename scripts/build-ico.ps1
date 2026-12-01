# Builds packaging/windows/icon.ico (the Windows exe and installer icon) from the largest image in
# packaging/icon.icns. Run on Windows after scripts/build-icon.sh (macOS) changes the icon:
#   powershell -ExecutionPolicy Bypass -File scripts/build-ico.ps1
# macOS icons leave about a tenth of the square empty on each side; Windows icons fill it, so the
# margin is cut off first. Each size is a PNG inside the .ico (Windows Vista and later read these).
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path -Parent $PSScriptRoot

# The icns is a list of (type, length, data); ic10 is the 1024px PNG, ic09 the 512px one.
$icns = [System.IO.File]::ReadAllBytes((Join-Path $root 'packaging\icon.icns'))
function Read-BE([byte[]]$b, [int]$i) { ([int]$b[$i] -shl 24) -bor ([int]$b[$i + 1] -shl 16) -bor ([int]$b[$i + 2] -shl 8) -bor [int]$b[$i + 3] }
$png = $null
foreach ($want in 'ic10', 'ic09') {
    $i = 8
    while ($i -lt $icns.Length -and -not $png) {
        $type = [System.Text.Encoding]::ASCII.GetString($icns, $i, 4)
        $len = Read-BE $icns ($i + 4)
        if ($type -eq $want) { $png = $icns[($i + 8)..($i + $len - 1)] }
        $i += $len
    }
    if ($png) { break }
}
if (-not $png) { throw 'icon.icns に ic10・ic09 がありません' }
$src = [System.Drawing.Bitmap]::FromStream((New-Object System.IO.MemoryStream (, [byte[]]$png)))

# The drawn square: everything not (nearly) transparent, made square around its centre.
$data = $src.LockBits((New-Object System.Drawing.Rectangle 0, 0, $src.Width, $src.Height), 'ReadOnly', 'Format32bppArgb')
$bytes = New-Object byte[] ($data.Stride * $src.Height)
[System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
$src.UnlockBits($data)
$minX = $src.Width; $minY = $src.Height; $maxX = -1; $maxY = -1
for ($y = 0; $y -lt $src.Height; $y++) {
    $row = $y * $data.Stride
    for ($x = 0; $x -lt $src.Width; $x++) {
        if ($bytes[$row + $x * 4 + 3] -gt 16) {
            if ($x -lt $minX) { $minX = $x }; if ($x -gt $maxX) { $maxX = $x }
            if ($y -lt $minY) { $minY = $y }; if ($y -gt $maxY) { $maxY = $y }
        }
    }
}
$side = [Math]::Max($maxX - $minX + 1, $maxY - $minY + 1)
$cx = ($minX + $maxX + 1) / 2; $cy = ($minY + $maxY + 1) / 2
$crop = New-Object System.Drawing.RectangleF ([float]($cx - $side / 2)), ([float]($cy - $side / 2)), ([float]$side), ([float]$side)

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$images = foreach ($s in $sizes) {
    $bmp = New-Object System.Drawing.Bitmap $s, $s
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.DrawImage($src, (New-Object System.Drawing.RectangleF 0, 0, $s, $s), $crop, [System.Drawing.GraphicsUnit]::Pixel)
    $g.Dispose()
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    , $ms.ToArray()
}
$srcWidth = $src.Width
$src.Dispose()

$out = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $out
# ICONDIR: reserved, type 1 (icon), count.
$w.Write([UInt16]0); $w.Write([UInt16]1); $w.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $s = $sizes[$i]
    # ICONDIRENTRY: width and height (0 means 256), colours, reserved, planes, bits, size, offset.
    $w.Write([byte]($s % 256)); $w.Write([byte]($s % 256)); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([UInt16]1); $w.Write([UInt16]32)
    $w.Write([UInt32]$images[$i].Length); $w.Write([UInt32]$offset)
    $offset += $images[$i].Length
}
foreach ($bytes in $images) { $w.Write($bytes) }
$w.Flush()
$path = Join-Path $root 'packaging\windows\icon.ico'
[System.IO.File]::WriteAllBytes($path, $out.ToArray())
"$path ($($sizes -join ', ') px, cropped to the drawn ${side}px of ${srcWidth}px)"
