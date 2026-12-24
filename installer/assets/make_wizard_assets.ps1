# 生成格式工厂安装向导品牌素材（纸白 #F4F3EF / 深墨 #1E1D1A / 强调蓝 #2B59C3）
Add-Type -AssemblyName System.Drawing

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$paper = '#F4F3EF'
$ink0 = '#141310'
$ink1 = '#26231E'
$ink = '#1E1D1A'
$white = '#FAF8F4'
$accent = '#2B59C3'
$accentLight = '#A9BBDE'
$muted = '#C9C4BA'
$muted2 = '#8C877E'
$green = '#1C8A5A'

function Col([string]$hex, [int]$alpha = 255) {
  $c = [System.Drawing.ColorTranslator]::FromHtml($hex)
  if ($alpha -ge 255) { return $c }
  return [System.Drawing.Color]::FromArgb($alpha, $c.R, $c.G, $c.B)
}
function New-Path([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
  $p = [System.Drawing.Drawing2D.GraphicsPath]::new()
  $d = [float]($r * 2)
  if ($r -le 0) { $p.AddRectangle([System.Drawing.RectangleF]::new($x, $y, $w, $h)); return $p }
  $p.AddArc($x, $y, $d, $d, 180, 90)
  $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
  $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
  $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
  $p.CloseFigure()
  return $p
}
function Fill-RR($g, [string]$hex, [float]$x, [float]$y, [float]$w, [float]$h, [float]$r, [int]$alpha = 255) {
  $p = New-Path $x $y $w $h $r
  $b = [System.Drawing.SolidBrush]::new((Col $hex $alpha))
  $g.FillPath($b, $p)
  $b.Dispose(); $p.Dispose()
}
function Stroke-RR($g, [string]$hex, [float]$x, [float]$y, [float]$w, [float]$h, [float]$r, [float]$pw, [int]$alpha = 255) {
  $p = New-Path $x $y $w $h $r
  $pen = [System.Drawing.Pen]::new((Col $hex $alpha), $pw)
  $g.DrawPath($pen, $p)
  $pen.Dispose(); $p.Dispose()
}
function Font([string]$name, [float]$px, [System.Drawing.FontStyle]$style = [System.Drawing.FontStyle]::Regular) {
  return [System.Drawing.Font]::new($name, $px, $style, [System.Drawing.GraphicsUnit]::Pixel)
}
function Draw-Text($g, [string]$text, [System.Drawing.Font]$f, [string]$hex, [float]$x, [float]$y, [int]$alpha = 255) {
  $b = [System.Drawing.SolidBrush]::new((Col $hex $alpha))
  $g.DrawString($text, $f, $b, $x, $y)
  $b.Dispose()
}
function Draw-Center($g, [string]$text, [System.Drawing.Font]$f, [string]$hex, [float]$x, [float]$y, [float]$w, [float]$h) {
  $sf = [System.Drawing.StringFormat]::new()
  $sf.Alignment = [System.Drawing.StringAlignment]::Center
  $sf.LineAlignment = [System.Drawing.StringAlignment]::Center
  $b = [System.Drawing.SolidBrush]::new((Col $hex))
  $g.DrawString($text, $f, $b, [System.Drawing.RectangleF]::new($x, $y, $w, $h), $sf)
  $b.Dispose(); $sf.Dispose()
}
function New-Canvas([int]$w, [int]$h) {
  $bmp = [System.Drawing.Bitmap]::new($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
  $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  return @($bmp, $g)
}

function Draw-Background([int]$W, [int]$H, [string]$outPath) {
  $pair = New-Canvas $W $H
  $bmp = $pair[0]; $g = $pair[1]
  $sx = $W / 994.0; $sy = $H / 720.0
  $g.ScaleTransform($sx, $sy)
  $g.Clear((Col $paper))

  # 顶部浅色纸感页眉带（Inno 默认页标题为黑色，浅底保证清晰可读；深色品牌主视觉留给欢迎/完成页左侧）
  $rect = [System.Drawing.RectangleF]::new(0, 0, 994, 88)
  $grad = [System.Drawing.Drawing2D.LinearGradientBrush]::new($rect, (Col '#FBF9F5'), (Col '#F6F3EC'), 0.0)
  $g.FillRectangle($grad, $rect); $grad.Dispose()

  # 页眉右侧：同心圆环 + 细点阵，呼应主程序「松雾青 / 纸白」的轻装饰
  for ($i = 0; $i -lt 3; $i++) {
    $r = 36 + $i * 26
    $pen = [System.Drawing.Pen]::new((Col $accent (40 - $i * 10)), 1.4)
    $g.DrawEllipse($pen, 794 - $r, 44 - $r, $r * 2, $r * 2)
    $pen.Dispose()
  }
  $dotBrush = [System.Drawing.SolidBrush]::new((Col $ink 42))
  for ($dx = 0; $dx -lt 7; $dx++) {
    for ($dy = 0; $dy -lt 3; $dy++) {
      $g.FillEllipse($dotBrush, 636 + $dx * 12, 60 + $dy * 10, 2.2, 2.2)
    }
  }
  $dotBrush.Dispose()
  $dotB = [System.Drawing.SolidBrush]::new((Col $accent 200))
  $g.FillEllipse($dotB, 792, 42, 4, 4); $dotB.Dispose()

  # 页眉下沿：细分隔线 + 由蓝渐隐的强调线
  $penBorder = [System.Drawing.Pen]::new((Col '#E3E0D9'), 1.0)
  $g.DrawLine($penBorder, 0, 88, 994, 88); $penBorder.Dispose()
  $lineRect = [System.Drawing.RectangleF]::new(0, 89, 994, 3)
  $lineGrad = [System.Drawing.Drawing2D.LinearGradientBrush]::new($lineRect, (Col $accent 255), (Col $accent 18), 0.0)
  $g.FillRectangle($lineGrad, $lineRect); $lineGrad.Dispose()

  # 纸面下方轻装饰（避开 x=60..930 的正文区，主要在右下 / 左下角）
  $c1 = [System.Drawing.SolidBrush]::new((Col $accent 10))
  $g.FillEllipse($c1, 792, 520, 420, 420); $c1.Dispose()
  $pen1 = [System.Drawing.Pen]::new((Col $accent 26), 1.6)
  $g.DrawEllipse($pen1, 792, 520, 420, 420); $pen1.Dispose()
  $pen2 = [System.Drawing.Pen]::new((Col $accent 18), 1.2)
  $g.DrawEllipse($pen2, 852, 580, 300, 300); $pen2.Dispose()
  $c2 = [System.Drawing.SolidBrush]::new((Col $green 9))
  $g.FillEllipse($c2, -160, 610, 330, 330); $c2.Dispose()

  # 底部版权（左下，避开右侧按钮区）
  $fFoot = Font 'Microsoft YaHei' 10.5
  Draw-Text $g '© 2026 FormatFactory Rust Project  ·  安装向导' $fFoot $muted2 44 690
  $fFoot.Dispose()

  $g.Dispose()
  $bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

function Draw-Hero([int]$W, [int]$H, [string]$outPath) {
  $pair = New-Canvas $W $H
  $bmp = $pair[0]; $g = $pair[1]
  $g.ScaleTransform(($W / 336.0), ($H / 643.0))
  $g.Clear([System.Drawing.Color]::Transparent)

  $card = New-Path 0 0 336 643 26
  $rect = [System.Drawing.RectangleF]::new(0, 0, 336, 643)
  $grad = [System.Drawing.Drawing2D.LinearGradientBrush]::new($rect, (Col $ink0), (Col $ink1), 90.0)
  $g.FillPath($grad, $card); $grad.Dispose()

  # 圆角内装饰
  $oldClip = $g.Clip
  $g.SetClip($card)
  $glow1 = [System.Drawing.SolidBrush]::new((Col $accent 60))
  $g.FillEllipse($glow1, -120, 470, 360, 360); $glow1.Dispose()
  $glow2 = [System.Drawing.SolidBrush]::new((Col '#3D6AD4' 35))
  $g.FillEllipse($glow2, 160, 430, 300, 300); $glow2.Dispose()
  for ($i = 0; $i -lt 3; $i++) {
    $rr = 130 + $i * 42
    $pen = [System.Drawing.Pen]::new((Col '#8FA9DA' (45 - $i * 10)), 1.6)
    $g.DrawEllipse($pen, 336 - $rr, 643 - $rr, $rr * 2, $rr * 2); $pen.Dispose()
  }
  $g.Clip = $oldClip

  Stroke-RR $g '#FFFFFF' 0.5 0.5 335 642 26 1.2 30

  # 品牌徽标（反白）
  Fill-RR $g $white 30 32 62 62 16
  $fLogo = Font 'Segoe UI' 28 ([System.Drawing.FontStyle]::Bold)
  Draw-Center $g 'FF' $fLogo $ink 30 32 62 62
  $fLogo.Dispose()
  Fill-RR $g $accent 76 76 10 10 3
  Stroke-RR $g '#D8D3C8' 30.5 32.5 61 61 15.5 1 120

  # 标题与副标题
  $fTitle = Font 'Microsoft YaHei' 28 ([System.Drawing.FontStyle]::Bold)
  Draw-Text $g '格式工厂' $fTitle $white 30 112
  $fTitle.Dispose()
  $fSub = Font 'Microsoft YaHei' 13
  Draw-Text $g 'RUST 版  ·  安装向导' $fSub $accentLight 31 158
  $fSub.Dispose()

  # 分隔线
  $penLine = [System.Drawing.Pen]::new((Col '#FFFFFF' 44), 1.0)
  $g.DrawLine($penLine, 30, 192, 306, 192); $penLine.Dispose()

  # 一句话定位
  $fTag = Font 'Microsoft YaHei' 13
  Draw-Text $g '视频 · 音频 · 图片 · 压缩解压' $fTag $muted 30 210
  $fTag.Dispose()

  # 安装内容
  $fHead = Font 'Microsoft YaHei' 11.5 ([System.Drawing.FontStyle]::Bold)
  Draw-Text $g '安装内容' $fHead '#8FA3C4' 30 262
  $fHead.Dispose()
  $items = @(
    '内置 FFmpeg 转换引擎',
    '视频 / 音频 / 图片批量处理',
    '内置压缩与解压 · 无广告',
    '纸白 / 夜幕 / 松雾青 三套主题'
  )
  $fItem = Font 'Microsoft YaHei' 13
  $y = 294
  foreach ($it in $items) {
    $b = [System.Drawing.SolidBrush]::new((Col $accent 255))
    $g.FillEllipse($b, 31, $y + 7, 7, 7); $b.Dispose()
    Draw-Text $g $it $fItem '#E8E4DA' 50 $y
    $y += 36
  }
  $fItem.Dispose()

  # 格式胶囊
  $tags = @('MP4', 'MKV', 'MP3', 'JPG')
  $fTag2 = Font 'Segoe UI' 11 ([System.Drawing.FontStyle]::Bold)
  $tx = 30
  foreach ($t in $tags) {
    Fill-RR $g '#25231F' $tx 470 56 28 14
    Stroke-RR $g '#3E3B34' $tx 470 56 28 14 1 255
    Draw-Center $g $t $fTag2 $muted $tx 470 56 28
    $tx += 65
  }
  $fTag2.Dispose()

  # 底部版本信息
  $penLine2 = [System.Drawing.Pen]::new((Col '#FFFFFF' 34), 1.0)
  $g.DrawLine($penLine2, 30, 574, 306, 574); $penLine2.Dispose()
  $fVer = Font 'Microsoft YaHei' 12
  Draw-Text $g 'v1.1.0  ·  Windows x64' $fVer $accentLight 30 592
  $fVer.Dispose()
  $fBrand = Font 'Segoe UI' 10.5
  Draw-Text $g 'FormatFactory Rust' $fBrand '#7C7870' 30 616
  $fBrand.Dispose()

  $g.Dispose()
  $bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

function Draw-SmallLogo([int]$Size, [string]$outPath) {
  $pair = New-Canvas $Size $Size
  $bmp = $pair[0]; $g = $pair[1]
  $g.ScaleTransform(($Size / 147.0), ($Size / 147.0))
  $g.Clear([System.Drawing.Color]::Transparent)
  Fill-RR $g $ink 12 12 123 123 28
  Stroke-RR $g '#3A3832' 12.5 12.5 122 122 27.5 1.5 255
  $f = Font 'Segoe UI' 46 ([System.Drawing.FontStyle]::Bold)
  Draw-Center $g 'FF' $f $white 12 12 123 123
  $f.Dispose()
  Fill-RR $g $accent 91 91 20 20 6
  $g.Dispose()
  $bmp.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}

# 三种 DPI 尺寸的背景
Draw-Background 994 720 (Join-Path $scriptDir 'wizard_back_994x720.png')
Draw-Background 796 576 (Join-Path $scriptDir 'wizard_back_796x576.png')
Draw-Background 596 432 (Join-Path $scriptDir 'wizard_back_596x432.png')
# 欢迎 / 完成页左侧主视觉
Draw-Hero 336 643 (Join-Path $scriptDir 'wizard_hero_336x643.png')
# 各页右上角小徽标
Draw-SmallLogo 147 (Join-Path $scriptDir 'wizard_small_147.png')

Get-ChildItem $scriptDir -Filter 'wizard_*.png' | ForEach-Object { "{0}  {1}" -f $_.Name, $_.Length }