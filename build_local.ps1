# 本机一键构建：自动选择可用 MinGW 工具链，并在纯 ASCII 目录中构建，成功后回填 dist\win
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$cargoBin = 'C:\Users\10290\.cargo\bin'
$cargo = Join-Path $cargoBin 'cargo.exe'
if (-not (Test-Path -LiteralPath $cargo)) { throw "未找到 Cargo：$cargo" }

$winlibs = 'C:\Users\10290\AppData\Local\fftools\winlibs\mingw64\bin'
$localMingw = Join-Path $root '.toolchain\mingw64\bin'
$mingw = if (Test-Path -LiteralPath (Join-Path $winlibs 'gcc.exe')) { $winlibs } else { $localMingw }
if (-not (Test-Path -LiteralPath (Join-Path $mingw 'gcc.exe'))) {
    throw "未找到可用的 gcc.exe：请检查 $winlibs 或 $localMingw"
}
$env:Path = "$mingw;$cargoBin;$env:Path"

# 中文/空格路径会让 windres/dlltool 失败：镜像到纯 ASCII 的构建目录
$nonAscii = ($root.ToCharArray() | Where-Object { [int]$_ -gt 127 }).Count -gt 0
if ($nonAscii -or $root -match '\s') {
    $buildDir = Join-Path $env:LOCALAPPDATA 'ffbuild\FormatFactoryRS'
    New-Item -ItemType Directory -Force -Path $buildDir | Out-Null
    & robocopy $root $buildDir /MIR /XD target .toolchain dist /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "镜像源码到构建目录失败：$LASTEXITCODE" }
} else {
    $buildDir = $root
}

Push-Location $buildDir
try {
    if ($args.Count -gt 0) {
        & $cargo @args
    } else {
        & $cargo build --release
    }
    $code = $LASTEXITCODE
    if ($code -ne 0) { throw "cargo 执行失败：$code" }
    $exe = Join-Path $buildDir 'target\release\FormatFactory.exe'
    if (Test-Path -LiteralPath $exe) {
        $dist = Join-Path $root 'dist\win'
        New-Item -ItemType Directory -Force -Path $dist | Out-Null
        Copy-Item -LiteralPath $exe -Destination (Join-Path $dist 'FormatFactory.exe') -Force
        Write-Output "已回填：$(Join-Path $dist 'FormatFactory.exe')"
    }
    exit 0
} finally {
    Pop-Location
}
