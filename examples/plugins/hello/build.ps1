# 构建示例插件并打包为可直接在「插件管理 → 安装插件」中选择的文件夹
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

Push-Location $here
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) {
        # 首次构建尚无 Cargo.lock 时去掉 --locked
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "cargo build 失败" }
    }
} finally {
    Pop-Location
}

$out = Join-Path $here "dist\hello-plugin"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Path $out | Out-Null

$dll = Join-Path $here "target\release\snap_ana_hello_plugin.dll"
Copy-Item $dll (Join-Path $out "snap_ana_hello_plugin.dll") -Force
Copy-Item (Join-Path $here "manifest.json") (Join-Path $out "manifest.json") -Force

Write-Host "插件包已生成：$out"
Write-Host "请在 Snap.Ana「插件管理 → 安装插件」中选择这个文件夹。"
