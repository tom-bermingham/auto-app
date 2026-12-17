@echo off
setlocal EnableExtensions DisableDelayedExpansion
pushd "%~dp0" || exit /b 1
if exist "bin\windows-x64\auto.exe" (
    "bin\windows-x64\auto.exe" %*
    if errorlevel 1 goto failed
    goto :eof
)
if exist "target\release\auto.exe" goto launch
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo.exe >nul 2>&1
if errorlevel 1 (
    echo Install stable Rust from https://rustup.rs/ and Visual Studio Build Tools with Desktop development with C++.
    goto failed
)
where rustup.exe >nul 2>&1
if errorlevel 1 (
    echo Install Rust using rustup from https://rustup.rs/ then reopen this file.
    goto failed
)
set /p RUSTUP_TOOLCHAIN=<scripts\rust-version
rustup.exe run "%RUSTUP_TOOLCHAIN%" rustc --version 2>nul || rustup.exe toolchain install "%RUSTUP_TOOLCHAIN%" --profile minimal
if errorlevel 1 (
    echo Checking the stable Rust toolchain.
    set "RUSTUP_TOOLCHAIN=stable"
    rustup.exe toolchain install stable --profile minimal
    if errorlevel 1 goto failed
)
if not exist "web\dist\index.html" goto web
if exist "web\dist\assets\" goto native
:web
where npm.cmd >nul 2>&1
if errorlevel 1 (
    echo This checkout needs a client build. Install Node.js 24 from https://nodejs.org/ and try again.
    goto failed
)
call npm.cmd --prefix web ci --no-audit --no-fund
if errorlevel 1 goto failed
call npm.cmd --prefix web run build
if errorlevel 1 goto failed

:native
echo Building AUTO 2.5. The first build downloads dependencies and can take several minutes.
cargo.exe build --locked --release -p auto-server --target-dir target
if errorlevel 1 goto failed

:launch
echo Opening AUTO. Keep this window open while you work. Press Ctrl+C here to stop the host.
"target\release\auto.exe" %*
if errorlevel 1 goto failed
popd
exit /b 0

:failed
echo AUTO could not start. Review the message above.
pause
popd
exit /b 1
