#requires -Version 5.1
<#
.SYNOPSIS
  Build and stage the pure-Rust `qagent` CLI into an installable directory with its runtime
  assets, then verify the staged package from an unrelated working directory.

.DESCRIPTION
  Default output: dist/rust/qagent/
    qagent.exe
    resources/qagent/OPPORTUNITY_FRAMEWORK.md
    resources/qagent/knowledge/expert_protocol.json
    resources/qagent/knowledge/historical_cases.json
    resources/qagent/knowledge/episode_pilot_sources.json
    MANIFEST.txt   (sha256 / size / relative path)
    VERIFY.txt     (install-state checks actually run)

  The release binary resolves ExpertPaths and qagent-episode resources beside the executable
  (`resources/qagent/...`), never from a source checkout; see rust/PACKAGING.md.

.PARAMETER SkipBuild
  Reuse the existing rust/app/target/release/qagent.exe instead of running cargo build.

.PARAMETER NoVerify
  Stage the package and manifest only; skip the executable checks.

.PARAMETER CargoExe
  Explicit cargo executable path (otherwise PATH, then F:\环境\rust\cargo\bin\cargo.exe,
  then %USERPROFILE%\.cargo\bin\cargo.exe).

.PARAMETER OutputDir
  Target directory (default: <repo>/dist/rust/qagent).
#>
param(
    [switch]$SkipBuild,
    [switch]$NoVerify,
    [string]$CargoExe = "",
    [string]$OutputDir = ""
)

$ErrorActionPreference = "Stop"

function Fail([string]$Message) {
    Write-Host "PACKAGE FAILED: $Message" -ForegroundColor Red
    exit 1
}

function Resolve-Cargo([string]$Explicit) {
    if ($Explicit) {
        if (Test-Path -LiteralPath $Explicit -PathType Leaf) { return (Resolve-Path -LiteralPath $Explicit).Path }
        $cmd = Get-Command $Explicit -ErrorAction SilentlyContinue
        if ($cmd) { return $cmd.Source }
        Fail "cargo executable not found: $Explicit"
    }
    # Prefer a real rustup/cargo executable over PATH shims such as npm's `cargo.cmd`
    # (some hosts expose unrelated `cargo`/rust-anything shims earlier on PATH).
    $candidates = @()
    if ($env:CARGO_HOME) { $candidates += (Join-Path $env:CARGO_HOME "bin\cargo.exe") }
    $candidates += @(
        "F:\环境\rust\cargo\bin\cargo.exe",
        (Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"),
        "C:\Users\$env:USERNAME\.cargo\bin\cargo.exe"
    )
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) { return $candidate }
    }
    $cmd = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if ($cmd -and $cmd.Source -match '\.exe$') { return $cmd.Source }
    Fail "cargo.exe not found (PATH cargo shims are ignored); pass -CargoExe <path to cargo.exe>"
}

function Quote-Arg([string]$Argument) {
    if ($Argument -match '[\s"]') {
        return '"' + ($Argument -replace '"', '\"') + '"'
    }
    return $Argument
}

function Invoke-Packaged {
    param(
        [string]$Exe,
        [string]$Cwd,
        [string[]]$Arguments,
        [hashtable]$SetEnv = @{},
        [string[]]$RemoveEnv = @()
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.WorkingDirectory = $Cwd
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8
    $psi.Arguments = (($Arguments | ForEach-Object { Quote-Arg $_ }) -join " ")
    foreach ($key in $RemoveEnv) {
        if ($psi.EnvironmentVariables.ContainsKey($key)) { $psi.EnvironmentVariables.Remove($key) }
    }
    foreach ($key in $SetEnv.Keys) {
        $psi.EnvironmentVariables[$key] = [string]$SetEnv[$key]
    }
    $process = [System.Diagnostics.Process]::Start($psi)
    $stdout = $process.StandardOutput.ReadToEnd()
    $stderr = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    return [pscustomobject]@{
        Code = $process.ExitCode
        Stdout = $stdout
        Stderr = $stderr
    }
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir
if (-not (Test-Path -LiteralPath (Join-Path $repoRoot "rust\app\Cargo.toml") -PathType Leaf)) {
    Fail "cannot locate repository root from script path: $repoRoot"
}
if (-not $OutputDir) { $OutputDir = Join-Path $repoRoot "dist\rust\qagent" }
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)

$fallbackEnv = "RUST_ANYTHING_FALLBACK_LOG"
$removeEnv = @(
    "QAGENT_HOME", "QAGENT_CONFIG", "QAGENT_APP_FIXTURE", "QAGENT_FRAMEWORK_PATH",
    "QAGENT_KNOWLEDGE_DIR", "LLM_BASE_URL", "LLM_MODEL", "LLM_API_KEY", "FEISHU_APP_SECRET",
    "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
    "http_proxy", "https_proxy", "all_proxy", "no_proxy",
    "SSL_CERT_FILE", "SSL_CERT_DIR", $fallbackEnv
)

# ---------------------------------------------------------------------------
# 1. Build the release binary
# ---------------------------------------------------------------------------
$cargo = $null
$releaseExe = Join-Path $repoRoot "rust\app\target\release\qagent.exe"
if (-not $SkipBuild) {
    $cargo = Resolve-Cargo $CargoExe
    $env:CARGO_NET_OFFLINE = "true"
    Write-Host "[1/4] cargo build --release (offline): rust/app"
    $buildOutput = & $cargo build --release --manifest-path (Join-Path $repoRoot "rust\app\Cargo.toml") --offline --bin qagent 2>&1
    $buildCode = $LASTEXITCODE
    if ($buildCode -ne 0) {
        $buildOutput | Select-Object -Last 30 | ForEach-Object { Write-Host $_ }
        Fail "cargo build --release failed with exit code $buildCode"
    }
    Write-Host "      release build OK"
} else {
    Write-Host "[1/4] -SkipBuild: reusing $releaseExe"
}
if (-not (Test-Path -LiteralPath $releaseExe -PathType Leaf)) {
    Fail "release binary not found: $releaseExe"
}

# ---------------------------------------------------------------------------
# 2. Stage package + assets (install layout)
# ---------------------------------------------------------------------------
Write-Host "[2/4] staging $OutputDir"
if (Test-Path -LiteralPath $OutputDir) {
    $resolvedOutput = [System.IO.Path]::GetFullPath($OutputDir)
    $resolvedRoot = [System.IO.Path]::GetFullPath($repoRoot)
    if ($resolvedOutput -eq $resolvedRoot -or $resolvedOutput -eq [System.IO.Path]::GetPathRoot($resolvedOutput)) {
        Fail "refusing to clean unsafe OutputDir: $OutputDir"
    }
    Remove-Item -LiteralPath $OutputDir -Recurse -Force
}
$knowledgeOut = Join-Path $OutputDir "resources\qagent\knowledge"
New-Item -ItemType Directory -Force -Path $knowledgeOut | Out-Null

$assets = @(
    @{ Source = (Join-Path $repoRoot "docs\OPPORTUNITY_FRAMEWORK.md"); Target = "resources/qagent/OPPORTUNITY_FRAMEWORK.md"; Required = $true },
    @{ Source = (Join-Path $repoRoot "src\qagent\knowledge\expert_protocol.json"); Target = "resources/qagent/knowledge/expert_protocol.json"; Required = $true },
    @{ Source = (Join-Path $repoRoot "src\qagent\knowledge\historical_cases.json"); Target = "resources/qagent/knowledge/historical_cases.json"; Required = $true },
    @{ Source = (Join-Path $repoRoot "src\qagent\knowledge\episode_pilot_sources.json"); Target = "resources/qagent/knowledge/episode_pilot_sources.json"; Required = $true }
)
foreach ($asset in $assets) {
    if (-not (Test-Path -LiteralPath $asset.Source -PathType Leaf)) {
        Fail "missing asset source: $($asset.Source)"
    }
    $destination = Join-Path $OutputDir ($asset.Target -replace '/', '\')
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
    Copy-Item -LiteralPath $asset.Source -Destination $destination -Force
    if ((Get-Item -LiteralPath $destination).Length -le 0) {
        Fail "staged asset is empty: $destination"
    }
}
Copy-Item -LiteralPath $releaseExe -Destination (Join-Path $OutputDir "qagent.exe") -Force

$manifestLines = @("# qagent pure-Rust package manifest", "# staged: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')", "# sha256  bytes  path")
$manifestFiles = @("qagent.exe") + ($assets | ForEach-Object { $_.Target })
foreach ($relative in $manifestFiles) {
    $absolute = Join-Path $OutputDir ($relative -replace '/', '\')
    $hash = (Get-FileHash -LiteralPath $absolute -Algorithm SHA256).Hash.ToLowerInvariant()
    $size = (Get-Item -LiteralPath $absolute).Length
    $manifestLines += ("{0}  {1}  {2}" -f $hash, $size, $relative)
}
Set-Content -LiteralPath (Join-Path $OutputDir "MANIFEST.txt") -Value ($manifestLines -join "`n") -Encoding UTF8

# ---------------------------------------------------------------------------
# 3. Verify the staged package from an unrelated cwd, no QAGENT_*/LLM_* env
# ---------------------------------------------------------------------------
$verifyLines = New-Object System.Collections.Generic.List[string]
$verifyFailures = New-Object System.Collections.Generic.List[string]
$verifyEnabled = -not $NoVerify
$tempRoot = $null
$exe = Join-Path $OutputDir "qagent.exe"

function Add-Verify([string]$Line, [bool]$Ok) {
    $status = if ($Ok) { "PASS" } else { "FAIL" }
    $script:verifyLines.Add("[$status] $Line")
    if (-not $Ok) { $script:verifyFailures.Add($Line) }
}

function Assert-FallbackEmpty([string]$Label) {
    $fallback = Join-Path $script:tempRoot "fallback.log"
    $size = 0
    if (Test-Path -LiteralPath $fallback) { $size = (Get-Item -LiteralPath $fallback).Length }
    Add-Verify "$Label : no Python fallback (fallback log bytes=$size)" ($size -eq 0)
    if (Test-Path -LiteralPath $fallback) { Remove-Item -LiteralPath $fallback -Force }
}

if ($verifyEnabled) {
    Write-Host "[3/4] verifying relocated package copy (outside repo, cwd outside repo, QAGENT_*/LLM_* cleared)"
    $tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("qagent-pkg-verify-{0}-{1}" -f $PID, [DateTime]::UtcNow.Ticks)
    $work = Join-Path $tempRoot "work"
    $homeRoot = Join-Path $tempRoot "homes"
    $missingConfig = Join-Path $tempRoot "missing-config.json"
    New-Item -ItemType Directory -Force -Path $work, $homeRoot | Out-Null
    $fallbackLog = Join-Path $tempRoot "fallback.log"
    # Relocate the staged package outside the repository tree: exe-dir/ancestor lookup can
    # no longer reach the checkout's docs/ or src/qagent/knowledge, so every resource read
    # must come from the packaged resources/qagent/ assets.
    $relocated = Join-Path $tempRoot "install\qagent"
    Copy-Item -LiteralPath $OutputDir -Destination $relocated -Recurse
    $exe = Join-Path $relocated "qagent.exe"
    $verifyLines.Add("relocated package: $relocated (outside repo, cwd=$work)")

    # 3a. --help
    $help = Invoke-Packaged -Exe $exe -Cwd $work -Arguments @("--help") -SetEnv @{ $fallbackEnv = $fallbackLog } -RemoveEnv $removeEnv
    $helpOk = ($help.Code -eq 0) -and ($help.Stdout -match "usage: qagent") -and ($help.Stderr -eq "")
    Add-Verify "--help: exit=$($help.Code), stdout_has_usage=$($help.Stdout -match 'usage: qagent'), stderr_empty=$([string]::IsNullOrEmpty($help.Stderr))" $helpOk
    Assert-FallbackEmpty "--help"

    # 3b. doctor offline (fully configured environment, no network/test probe)
    $doctorHome = Join-Path $homeRoot "doctor"
    $doctorEnv = @{
        QAGENT_HOME = $doctorHome; QAGENT_CONFIG = $missingConfig
        LLM_BASE_URL = "https://example.test/v1"; LLM_MODEL = "deepseek-v4-flash"; LLM_API_KEY = "sk-test-secret-1234567890"
        $fallbackEnv = $fallbackLog
    }
    $doctor = Invoke-Packaged -Exe $exe -Cwd $work -Arguments @("doctor") -SetEnv $doctorEnv -RemoveEnv $removeEnv
    $doctorJson = $null
    try { $doctorJson = $doctor.Stdout | ConvertFrom-Json } catch { }
    $doctorOk = ($doctor.Code -eq 0) -and ($null -ne $doctorJson) -and ($doctorJson.configuration_present.LLM_BASE_URL -eq $true) -and
        ($doctorJson.configuration_present.LLM_MODEL -eq $true) -and ($doctorJson.configuration_present.LLM_API_KEY -eq $true) -and
        ($doctorJson.configuration_source -eq "environment") -and ($doctor.Stderr -eq "") -and (-not ($doctor.Stdout -match "sk-test-secret-1234567890"))
    Add-Verify "doctor (offline): exit=$($doctor.Code), configuration_present all true=$($doctorJson.configuration_present.LLM_BASE_URL -and $doctorJson.configuration_present.LLM_MODEL -and $doctorJson.configuration_present.LLM_API_KEY), source=$($doctorJson.configuration_source), model=$($doctorJson.model), key_redacted=$(-not ($doctor.Stdout -match 'sk-test-secret-1234567890')), stderr_empty=$([string]::IsNullOrEmpty($doctor.Stderr))" $doctorOk
    Assert-FallbackEmpty "doctor offline"

    # 3c. ask with the recorded offline FakeClient fixture
    $askHome = Join-Path $homeRoot "ask"
    $askFixture = Join-Path $repoRoot "rust\app\tests\fixtures\agent-commands\ask-plain-reply.json"
    $askEnv = @{
        QAGENT_HOME = $askHome; QAGENT_CONFIG = $missingConfig; QAGENT_APP_FIXTURE = $askFixture
        $fallbackEnv = $fallbackLog
    }
    $ask = Invoke-Packaged -Exe $exe -Cwd $work -Arguments @("ask", "你可以做什么") -SetEnv $askEnv -RemoveEnv $removeEnv
    $askReport = Join-Path $askHome "reports\run-ask-plain.md"
    $askOk = ($ask.Code -eq 0) -and ($ask.Stdout -match "你好，我是离线助手。") -and ($ask.Stdout -match "运行: run-ask-plain \| completed") -and
        (Test-Path -LiteralPath $askReport -PathType Leaf) -and ($ask.Stderr -eq "")
    Add-Verify "ask (fixture): exit=$($ask.Code), reply_present=$($ask.Stdout -match '你好，我是离线助手。'), completed_line=$($ask.Stdout -match '运行: run-ask-plain \| completed'), report_exists=$(Test-Path -LiteralPath $askReport -PathType Leaf), stderr_empty=$([string]::IsNullOrEmpty($ask.Stderr))" $askOk
    Assert-FallbackEmpty "ask fixture"

    # 3d. episode run with the recorded offline fixture (protocol loaded from package resources)
    $episodeCwd = Join-Path $tempRoot "episode-in"
    Copy-Item -LiteralPath (Join-Path $repoRoot "rust\app-cases\episode-run-fixture.in") -Destination $episodeCwd -Recurse
    $episodeHome = Join-Path $tempRoot "qhome"
    New-Item -ItemType Directory -Force -Path (Join-Path $episodeHome "episodes") | Out-Null
    $episodeId = "e2000000000000000000000000000002"
    Copy-Item -LiteralPath (Join-Path $episodeCwd "episode-seed.json") -Destination (Join-Path $episodeHome "episodes\$episodeId.json") -Force
    $episodeEnv = @{
        QAGENT_HOME = $episodeHome; QAGENT_CONFIG = $missingConfig; QAGENT_APP_FIXTURE = "app-fixture.json"
        $fallbackEnv = $fallbackLog
    }
    $episode = Invoke-Packaged -Exe $exe -Cwd $episodeCwd -Arguments @("episode", "run", $episodeId, "--steps", "1") -SetEnv $episodeEnv -RemoveEnv $removeEnv
    $episodeJson = $null
    try { $episodeJson = $episode.Stdout | ConvertFrom-Json } catch { }
    $episodeOk = ($episode.Code -eq 0) -and ($null -ne $episodeJson) -and ($episodeJson.status -eq "completed") -and
        ($episodeJson.generated_steps -eq 1) -and ($episodeJson.episode_status -eq "active") -and
        (@($episodeJson.errors).Count -eq 0) -and ($episode.Stderr -eq "")
    Add-Verify "episode run (fixture, packaged protocol): exit=$($episode.Code), status=$($episodeJson.status), generated_steps=$($episodeJson.generated_steps), episode_status=$($episodeJson.episode_status), errors=$(@($episodeJson.errors).Count), stderr_empty=$([string]::IsNullOrEmpty($episode.Stderr))" $episodeOk
    Assert-FallbackEmpty "episode run fixture"

    # 3e. negative: package without expert_protocol.json must fail without source fallback
    $broken = Join-Path $tempRoot "broken-package"
    Copy-Item -LiteralPath $relocated -Destination $broken -Recurse
    Remove-Item -LiteralPath (Join-Path $broken "resources\qagent\knowledge\expert_protocol.json") -Force
    $brokenExe = Join-Path $broken "qagent.exe"
    $episodeCwd2 = Join-Path $tempRoot "episode-in-missing"
    Copy-Item -LiteralPath (Join-Path $repoRoot "rust\app-cases\episode-run-fixture.in") -Destination $episodeCwd2 -Recurse
    $episodeHome2 = Join-Path $tempRoot "qhome-missing"
    New-Item -ItemType Directory -Force -Path (Join-Path $episodeHome2 "episodes") | Out-Null
    Copy-Item -LiteralPath (Join-Path $episodeCwd2 "episode-seed.json") -Destination (Join-Path $episodeHome2 "episodes\$episodeId.json") -Force
    $brokenEnv = @{
        QAGENT_HOME = $episodeHome2; QAGENT_CONFIG = $missingConfig; QAGENT_APP_FIXTURE = "app-fixture.json"
        $fallbackEnv = $fallbackLog
    }
    $missingRun = Invoke-Packaged -Exe $brokenExe -Cwd $episodeCwd2 -Arguments @("episode", "run", $episodeId, "--steps", "1") -SetEnv $brokenEnv -RemoveEnv $removeEnv
    $missingCombined = ($missingRun.Stdout + "`n" + $missingRun.Stderr)
    $missingOk = ($missingRun.Code -ne 0) -and ($missingCombined -match "expert_protocol") -and (-not ($missingCombined -match "generated_steps"))
    Add-Verify "episode run without packaged expert_protocol.json: exit=$($missingRun.Code) (nonzero expected), error_mentions_expert_protocol=$($missingCombined -match 'expert_protocol'), no_success_output=$(-not ($missingCombined -match 'generated_steps'))" $missingOk
    Assert-FallbackEmpty "episode missing resource"

    # 3f. packaged episode evidence archive is present and valid JSON (same resource_path search)
    $sourcesPath = Join-Path $OutputDir "resources\qagent\knowledge\episode_pilot_sources.json"
    $sourcesOk = $false
    $sourcesCount = 0
    if (Test-Path -LiteralPath $sourcesPath -PathType Leaf) {
        try {
            $sourcesJson = Get-Content -LiteralPath $sourcesPath -Raw -Encoding UTF8 | ConvertFrom-Json
            $sourcesCount = @($sourcesJson).Count
            $sourcesOk = ($sourcesCount -gt 0)
        } catch { }
    }
    Add-Verify "resources/qagent/knowledge/episode_pilot_sources.json: present=$(Test-Path -LiteralPath $sourcesPath -PathType Leaf), entries=$sourcesCount, valid_json=$sourcesOk" $sourcesOk

    # 3g. replay self-contained rust/app-cases fixtures (same recorded args/env as the app-cases
    # TOMLs; inputs copied into temp; results checked semantically, not by byte golden).
    # Cases whose `.in` lacks their seed database (review-success-fixture, memory-*/runs-* seeded)
    # are intentionally not listed: app-cases' replay harness provisioned those homes separately,
    # so they cannot be reconstructed from the checked-in `.in` directory alone.
    $casesRoot = Join-Path $repoRoot "rust\app-cases"
    $caseTempRoot = Join-Path $tempRoot "app-cases"
    New-Item -ItemType Directory -Force -Path $caseTempRoot | Out-Null
    $appCases = @(
        @{ Name = "alloc-rebalance-fixture"; Args = @("allocation"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r) ($r.Stdout -match "## 建议：按策略调仓") -and ($r.Stdout -match "allocation_ready") -and ($r.Stdout -match "2026-09-21") } },
        @{ Name = "plan-rebalance-fixture"; Args = @("plan", "--cash", "10000", "--position", "513100:5000:5000", "--position", "510300:200:200"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r) ($r.Stdout -match "## 建议：按策略调仓") -and ($r.Stdout -match "plan_ready") -and ($r.Stdout -match "按清单先卖后买") } },
        @{ Name = "backtest-default-fixture"; Args = @("backtest", "--symbols", "510300", "513100", "512480", "--start", "2026-07-01", "--end", "2026-09-30"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r) ($r.Stdout -match "# 组合实验") -and ($r.Stdout -match '"holdout_end": "2026-09-30"') -and ($r.Stdout -match '"holdout_start": "2026-09-03"') } },
        @{ Name = "paper-create-default-fixture"; Args = @("paper", "create", "--start", "2026-04-20", "--end", "2026-04-24"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r, $qhome) $j = $r.Stdout | ConvertFrom-Json; ($j.status -eq "active") -and ($j.session_id -eq "0d000000000000000000000000000004") -and (Test-Path -LiteralPath (Join-Path $qhome "paper\0d000000000000000000000000000004.json") -PathType Leaf) } },
        @{ Name = "paper-run-fixture"; Args = @("paper", "run", "0a000000000000000000000000000001", "--steps", "1"); Fixture = $true; HomeMode = "qhome";
           Seed = "paper-seed.json"; SeedTarget = "paper\0a000000000000000000000000000001.json";
           Check = { param($r) $j = $r.Stdout | ConvertFrom-Json; ($j.status -eq "completed") -and ($j.generated_steps -eq 1) -and ($j.session_id -eq "0a000000000000000000000000000001") -and ($j.runs[0].run_id -eq "run-paper-run-1") -and ($j.runs[0].status -eq "completed") } },
        @{ Name = "paper-list-seeded"; Args = @("paper", "list"); Fixture = $false; HomeMode = "seed";
           Check = { param($r) $j = $r.Stdout | ConvertFrom-Json; $ids = @($j | ForEach-Object { $_.session_id }); ($ids.Count -eq 3) -and ($ids -contains "0a000000000000000000000000000001") -and ($ids -contains "0b000000000000000000000000000002") -and ($ids -contains "0c000000000000000000000000000003") } },
        @{ Name = "ask-file-fixture"; Args = @("ask", "看看材料", "--file", "evidence.md"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r, $qhome) ($r.Stdout -match "已读取授权材料（合成）。") -and ($r.Stdout -match "运行: run-chat-file \| completed") -and (Test-Path -LiteralPath (Join-Path $qhome "reports\run-chat-file.md") -PathType Leaf) } },
        @{ Name = "ask-file-read-material"; Args = @("ask", "看看材料", "--file", "evidence.md"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r, $qhome) ($r.Stdout -match "\[调用工具\] read_material") -and ($r.Stdout -match "已通过 read_material 读取授权文件 \[S1\]：合成授权材料，仅用于离线验证。") -and ($r.Stdout -match "运行: run-ask-read-material \| completed") -and (Test-Path -LiteralPath (Join-Path $qhome "reports\run-ask-read-material.md") -PathType Leaf) } },
        @{ Name = "ask-file-unauthorized"; Args = @("ask", "看看材料", "--file", "evidence.md"); Fixture = $true; HomeMode = "qhome"; ExpectExit = 1;
           Check = { param($r, $qhome) ($r.Stdout -match "未授权文件不在 --file 列表中，本次未读取该材料。") -and ($r.Stdout -match "read_material: Local file was not explicitly authorized with --file") -and ($r.Stdout -match "运行: run-ask-unauthorized \| partial") -and (Test-Path -LiteralPath (Join-Path $qhome "reports\run-ask-unauthorized.md") -PathType Leaf) } },
        @{ Name = "ask-file-unsupported-type"; Args = @("ask", "看看材料", "--file", "data.csv"); Fixture = $true; HomeMode = "qhome"; ExpectExit = 1;
           Check = { param($r, $qhome) ($r.Stdout -match "该文件类型不受支持，本次未读取。") -and ($r.Stdout -match "read_material: Only authorized TXT, Markdown and PDF files are supported") -and ($r.Stdout -match "运行: run-ask-unsupported \| partial") -and (Test-Path -LiteralPath (Join-Path $qhome "reports\run-ask-unsupported.md") -PathType Leaf) } },
        @{ Name = "episode-create-fixture"; Args = @("episode", "create", "--start", "2026-04-13", "--end", "2026-04-17", "--source", "akshare", "--event", "合成事件线索", "--hypothesis", "合成待验证假设"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r, $qhome) $j = $r.Stdout | ConvertFrom-Json; ($j.episode_id -eq "e1000000000000000000000000000001") -and ($j.status -eq "active") -and ($j.as_of -eq "2026-04-10") -and (Test-Path -LiteralPath (Join-Path $qhome "episodes\e1000000000000000000000000000001.json") -PathType Leaf) } },
        @{ Name = "episode-create-default-sources"; Args = @("episode", "create", "--start", "2026-04-13", "--end", "2026-04-17", "--source", "akshare", "--symbols", "510300", "--event", "合成事件线索", "--hypothesis", "合成待验证假设"); Fixture = $true; HomeMode = "qhome";
           Check = { param($r, $qhome) $j = $r.Stdout | ConvertFrom-Json; ($j.episode_id -eq "e1000000000000000000000000000001") -and ($j.status -eq "active") -and ($j.as_of -eq "2026-04-10") -and ($j.snapshot_id -eq "d76867cfc59b9df34cd5c45bf21d3e8a71b2bec7bf122fdfec48a8e7d7d9d002") -and (Test-Path -LiteralPath (Join-Path $qhome "episodes\e1000000000000000000000000000001.json") -PathType Leaf) } },
        @{ Name = "episode-status-active"; Args = @("episode", "status", "a1000000000000000000000000000001"); Fixture = $false; HomeMode = "seed";
           Check = { param($r) $j = $r.Stdout | ConvertFrom-Json; ($j.episode_id -eq "a1000000000000000000000000000001") -and ($j.status -eq "active") -and ($j.as_of -eq "2025-03-07") } },
        @{ Name = "episode-export-active"; Args = @("episode", "export", "a1000000000000000000000000000001"); Fixture = $false; HomeMode = "seed";
           Check = { param($r) $j = $r.Stdout | ConvertFrom-Json; $files = @($j.paths.PSObject.Properties | Where-Object { ($_.Value -is [string]) -and (Test-Path -LiteralPath $_.Value -PathType Leaf) }); ($j.episode_id -eq "a1000000000000000000000000000001") -and ($files.Count -ge 2) } },
        @{ Name = "episode-assess-active"; Args = @("episode", "assess", "a1000000000000000000000000000001"); Fixture = $false; HomeMode = "seed";
           Check = { param($r) $j = $r.Stdout | ConvertFrom-Json; ($j.episode_id -eq "a1000000000000000000000000000001") -and ($j.sample_kind -eq "incomplete_episode") -and ($j.structurally_complete -eq $false) } },
        @{ Name = "episode-run-forged-reference"; Args = @("episode", "run", "e2000000000000000000000000000002", "--steps", "1"); Fixture = $true; HomeMode = "qhome";
           Seed = "episode-seed.json"; SeedTarget = "episodes\e2000000000000000000000000000002.json"; ExpectExit = 1;
           Check = { param($r) $j = $r.Stdout | ConvertFrom-Json; $errors = @($j.errors); ($j.status -eq "partial") -and ($j.generated_steps -eq 1) -and ($j.episode_status -eq "active") -and ($j.runs[0].run_id -eq "run-episode-run-1") -and ($j.runs[0].status -eq "partial") -and ($j.runs[0].phase -eq "decision") -and (@($errors | Where-Object { $_ -eq "决策已执行并保存，但运行含缺口；已推进日不会重做。" }).Count -eq 1) } },
        @{ Name = "episode-run-early-outcome"; Args = @("episode", "run", "e2000000000000000000000000000002", "--steps", "1"); Fixture = $true; HomeMode = "qhome";
           Seed = "episode-seed.json"; SeedTarget = "episodes\e2000000000000000000000000000002.json"; ExpectExit = 1;
           Check = { param($r) $j = $r.Stdout | ConvertFrom-Json; $errors = @($j.errors); ($j.status -eq "partial") -and ($j.generated_steps -eq 1) -and ($j.episode_status -eq "active") -and ($j.runs[0].run_id -eq "run-episode-run-1") -and ($j.runs[0].status -eq "partial") -and ($j.runs[0].phase -eq "decision") -and (@($errors | Where-Object { $_ -eq "决策已执行并保存，但运行含缺口；已推进日不会重做。" }).Count -eq 1) } }
    )
    foreach ($case in $appCases) {
        $name = $case.Name
        $inSource = Join-Path $casesRoot ($name + ".in")
        if (-not (Test-Path -LiteralPath $inSource -PathType Container)) {
            Add-Verify "app-case $name : missing fixture directory $inSource" $false
            continue
        }
        $caseDir = Join-Path $caseTempRoot $name
        $caseCwd = Join-Path $caseDir "in"
        try {
            Copy-Item -LiteralPath $inSource -Destination $caseCwd -Recurse
            if ($case.HomeMode -eq "qhome") {
                $caseHome = Join-Path $caseDir "qhome"
                New-Item -ItemType Directory -Force -Path $caseHome | Out-Null
            } else {
                $caseHome = Join-Path $caseCwd "rust\qa-seed"
            }
            if ($case.Seed) {
                $seedSource = Join-Path $caseCwd $case.Seed
                $seedTarget = Join-Path $caseHome $case.SeedTarget
                New-Item -ItemType Directory -Force -Path (Split-Path -Parent $seedTarget) | Out-Null
                Copy-Item -LiteralPath $seedSource -Destination $seedTarget -Force
            }
        } catch {
            Add-Verify "app-case $name : setup error $_" $false
            continue
        }
        $caseEnv = @{ QAGENT_HOME = $caseHome; QAGENT_CONFIG = $missingConfig; $fallbackEnv = $fallbackLog }
        if ($case.Fixture) { $caseEnv["QAGENT_APP_FIXTURE"] = "app-fixture.json" }
        $result = Invoke-Packaged -Exe $exe -Cwd $caseCwd -Arguments $case.Args -SetEnv $caseEnv -RemoveEnv $removeEnv
        $ok = $false
        $reason = ""
        $expectedExit = if ($case.ContainsKey("ExpectExit")) { [int]$case.ExpectExit } else { 0 }
        if ($result.Code -ne $expectedExit) {
            $reason = "exit=$($result.Code) (expected $expectedExit)"
        } elseif (-not [string]::IsNullOrEmpty($result.Stderr)) {
            $reason = "stderr=" + $result.Stderr.Substring(0, [Math]::Min(160, $result.Stderr.Length))
        } else {
            try {
                $ok = [bool](& $case.Check $result $caseHome)
                if (-not $ok) { $reason = "semantic check failed" }
            } catch {
                $reason = "check error: $_"
            }
        }
        $detail = "exit=$($result.Code) (expected $expectedExit), stderr_empty=$([string]::IsNullOrEmpty($result.Stderr)), check=$ok"
        if ($reason) { $detail += ", reason=$reason" }
        Add-Verify "app-case $name ($($case.Args -join ' ')): $detail" $ok
        Assert-FallbackEmpty "app-case $name"
    }

    $verifyOk = ($verifyFailures.Count -eq 0)
    $verifyLines.Add("")
    $verifyLines.Add(("RESULT: " + $(if ($verifyOk) { "ALL PASS" } else { "FAILURES: " + ($verifyFailures -join "; ") })))
}

# ---------------------------------------------------------------------------
# 4. Write VERIFY.txt and summarize
# ---------------------------------------------------------------------------
if ($verifyEnabled) {
    Set-Content -LiteralPath (Join-Path $OutputDir "VERIFY.txt") -Value ($verifyLines -join "`n") -Encoding UTF8
}
Write-Host "[4/4] package ready: $OutputDir"
Write-Host "      manifest: $(Join-Path $OutputDir 'MANIFEST.txt')"
if ($verifyEnabled) { Write-Host "      verify:   $(Join-Path $OutputDir 'VERIFY.txt')" }
$totalBytes = (Get-ChildItem -LiteralPath $OutputDir -Recurse -File | Measure-Object -Property Length -Sum).Sum
Write-Host "      files: $((Get-ChildItem -LiteralPath $OutputDir -Recurse -File).Count), total bytes: $totalBytes, qagent.exe bytes: $((Get-Item -LiteralPath (Join-Path $OutputDir 'qagent.exe')).Length)"
if ($verifyEnabled -and -not $verifyOk) {
    $verifyLines | ForEach-Object { Write-Host $_ }
    if ($tempRoot -and (Test-Path -LiteralPath $tempRoot)) { Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue }
    Fail "package verification failed"
}
if ($tempRoot -and (Test-Path -LiteralPath $tempRoot)) { Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue }
if ($verifyEnabled) { $verifyLines | ForEach-Object { Write-Host $_ } }
Write-Host "PACKAGE OK"
