param(
    [string]$Profile = "release",
    [string[]]$Targets = @("armeabi-v7a", "arm64-v8a", "x86_64"),
    [int]$MinApi = 21,
    [switch]$SkipApk
)

$ErrorActionPreference = "Continue"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$Cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
$Rustup = Join-Path $env:USERPROFILE ".cargo\bin\rustup.exe"
if (-not (Test-Path $Cargo)) { $Cargo = "cargo" }
if (-not (Test-Path $Rustup)) { $Rustup = "rustup" }

# Locate Android SDK & NDK
$SdkDir = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA "Android\Sdk" }
if (-not (Test-Path $SdkDir)) { throw "Android SDK not found at $SdkDir. Set ANDROID_HOME." }
$NdkDir = if ($env:ANDROID_NDK_HOME) {
    $env:ANDROID_NDK_HOME
} else {
    $latest = Get-ChildItem (Join-Path $SdkDir "ndk") -Directory | Sort-Object Name -Descending | Select-Object -First 1
    if (-not $latest) { throw "No Android NDK found under $SdkDir\ndk" }
    $n28 = Get-ChildItem (Join-Path $SdkDir "ndk") -Directory -Filter "28.*" | Select-Object -First 1
    if ($n28) { $n28.FullName } else { $latest.FullName }
}

$ToolchainBin = Join-Path $NdkDir "toolchains\llvm\prebuilt\windows-x86_64\bin"
if (-not (Test-Path $ToolchainBin)) { throw "NDK LLVM toolchain not found at $ToolchainBin" }

Write-Host "Using Android SDK: $SdkDir"
Write-Host "Using Android NDK: $NdkDir (minApi=$MinApi, profile=$Profile)"

$AbiMap = @{
    "armeabi-v7a" = @{ Triple = "armv7-linux-androideabi"; Clang = "armv7a-linux-androideabi$MinApi-clang.cmd"; EnvKey = "ARMV7_LINUX_ANDROIDEABI"; CcKey = "armv7_linux_androideabi"; ExtraFlags = "" }
    "arm64-v8a"   = @{ Triple = "aarch64-linux-android";   Clang = "aarch64-linux-android$MinApi-clang.cmd";   EnvKey = "AARCH64_LINUX_ANDROID";   CcKey = "aarch64_linux_android";   ExtraFlags = "-C link-arg=-Wl,-z,max-page-size=16384" }
    "x86_64"      = @{ Triple = "x86_64-linux-android";    Clang = "x86_64-linux-android$MinApi-clang.cmd";    EnvKey = "X86_64_LINUX_ANDROID";    CcKey = "x86_64_linux_android";    ExtraFlags = "-C link-arg=-Wl,-z,max-page-size=16384" }
}

# Put MSYS2 ucrt64 bin BEFORE NDK bin so MSYS2 libclang.dll loads its matching libwinpthread-1.dll / libxml2.dll,
# while CARGO_TARGET_*_LINKER and CC_* still invoke NDK compilers by absolute path.
$MsysBin = if (Test-Path "C:\msys64\ucrt64\bin") { "C:\msys64\ucrt64\bin;" } else { "" }
$env:PATH = "$MsysBin$ToolchainBin;$env:USERPROFILE\.cargo\bin;$env:PATH"
if (Test-Path "C:\msys64\ucrt64\bin\libclang.dll") {
    $env:LIBCLANG_PATH = "C:\msys64\ucrt64\bin"
}
$Sysroot = Join-Path $NdkDir "toolchains\llvm\prebuilt\windows-x86_64\sysroot"
$env:ANDROID_NDK_HOME = $NdkDir
$env:ANDROID_HOME = $SdkDir
$ArExe = Join-Path $ToolchainBin "llvm-ar.exe"

Push-Location $RepoRoot
try {
    foreach ($abi in $Targets) {
        if (-not $AbiMap.ContainsKey($abi)) { throw "Unsupported ABI: $abi" }
        $info = $AbiMap[$abi]
        $triple = $info.Triple
        $clang = Join-Path $ToolchainBin $info.Clang
        if (-not (Test-Path $clang)) { throw "Missing NDK compiler: $clang" }

        Write-Host "`n=== Building watchkitty-jni for $abi ($triple, API $MinApi) ==="
        Set-Item "Env:CARGO_TARGET_$($info.EnvKey)_LINKER" $clang
        Set-Item "Env:CARGO_TARGET_$($info.EnvKey)_AR" $ArExe
        if ($info.ExtraFlags) {
            Set-Item "Env:CARGO_TARGET_$($info.EnvKey)_RUSTFLAGS" $info.ExtraFlags
        }
        Set-Item "Env:CC_$($info.CcKey)" $clang
        Set-Item "Env:AR_$($info.CcKey)" $ArExe
        $clangTarget = $info.Clang -replace '-clang(\.cmd)?$', ''
        Set-Item "Env:BINDGEN_EXTRA_CLANG_ARGS_$($info.CcKey)" "--sysroot=$($Sysroot.Replace('\','/')) --target=$clangTarget"

        $cargoArgs = @("build", "-p", "watchkitty-jni", "--target", $triple)
        if ($Profile -eq "release") { $cargoArgs += "--release" }
        & $Cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $abi ($LASTEXITCODE)" }

        $outSub = if ($Profile -eq "release") { "release" } else { "debug" }
        $soSrc = Join-Path $RepoRoot "target\$triple\$outSub\libwatchkitty_core.so"
        $jniDir = Join-Path $RepoRoot "android\app\src\main\jniLibs\$abi"
        New-Item -ItemType Directory -Force -Path $jniDir | Out-Null
        Copy-Item $soSrc (Join-Path $jniDir "libwatchkitty_core.so") -Force
        $mb = [math]::Round((Get-Item (Join-Path $jniDir "libwatchkitty_core.so")).Length / 1MB, 2)
        Write-Host "Copied $soSrc -> jniLibs\$abi\libwatchkitty_core.so ($mb MB)"
    }

    if (-not $SkipApk) {
        Write-Host "`n=== Building Watchkitty Android & Android TV APKs ==="
        $gradleBat = Get-ChildItem (Join-Path $env:USERPROFILE ".gradle\wrapper\dists") -Recurse -Filter "gradle.bat" -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1
        if (-not $gradleBat) {
            throw "Gradle not found in ~/.gradle/wrapper/dists. Install Gradle 9.1+ or open android/ in Android Studio."
        }
        $localProps = Join-Path $RepoRoot "android\local.properties"
        $escapedSdk = $SdkDir.Replace('\', '\\')
        "sdk.dir=$escapedSdk" | Set-Content -Path $localProps -Encoding ASCII
        $tasks = if ($Profile -eq "release") {
            @("assemblePhoneRelease", "assembleTvRelease")
        } else {
            @("assemblePhoneDebug", "assembleTvDebug")
        }
        Push-Location (Join-Path $RepoRoot "android")
        try {
            & $gradleBat.FullName @tasks --no-daemon
            if ($LASTEXITCODE -ne 0) { throw "Gradle build failed ($LASTEXITCODE)" }
        } finally {
            Pop-Location
        }

        if ($Profile -eq "release") {
            $distDir = Join-Path $RepoRoot "release-dist"
            New-Item -ItemType Directory -Force -Path $distDir | Out-Null
            $apkMap = @{
                "phone\release\app-phone-universal-release.apk"   = "watchkitty-android-universal.apk"
                "phone\release\app-phone-arm64-v8a-release.apk"   = "watchkitty-android-arm64-v8a.apk"
                "phone\release\app-phone-armeabi-v7a-release.apk" = "watchkitty-android-armeabi-v7a.apk"
                "phone\release\app-phone-x86_64-release.apk"      = "watchkitty-android-x86_64.apk"
                "tv\release\app-tv-universal-release.apk"         = "watchkitty-android-tv.apk"
                "tv\release\app-tv-armeabi-v7a-release.apk"       = "watchkitty-android-tv-armeabi-v7a.apk"
                "tv\release\app-tv-arm64-v8a-release.apk"         = "watchkitty-android-tv-arm64-v8a.apk"
            }
            $apkBase = Join-Path $RepoRoot "android\app\build\outputs\apk"
            foreach ($entry in $apkMap.GetEnumerator()) {
                $src = Join-Path $apkBase $entry.Key
                if (Test-Path $src) {
                    $dst = Join-Path $distDir $entry.Value
                    Copy-Item $src $dst -Force
                    $mb = [math]::Round((Get-Item $dst).Length / 1MB, 2)
                    Write-Host "Staged release APK: $($entry.Value) ($mb MB)"
                }
            }
        }
    }
} finally {
    Pop-Location
}
