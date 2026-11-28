@echo off
chcp 65001 >nul
title 中药材销售管理系统 - 安装程序（免管理员）

echo ============================================
echo   中药材销售管理系统 - 便携版安装脚本
echo ============================================
echo   免管理员权限：安装到当前用户目录（与 NSIS
echo   安装包 v1.12.0 起的 currentUser 模式一致）。
echo ============================================
echo.

set "INSTALL_DIR=%LOCALAPPDATA%\中药材销售管理系统"
set "APP_VERSION=1.20.0"
set "EXE_NAME=medicine-system.exe"

echo [1/4] 创建安装目录...
if not exist "%INSTALL_DIR%" mkdir "%INSTALL_DIR%"

echo [2/4] 复制程序文件...
copy /Y "%~dp0%EXE_NAME%" "%INSTALL_DIR%\%EXE_NAME%" >nul
if errorlevel 1 (
    echo 复制失败：通常是程序正在运行导致文件被占用。
    echo 请先关闭「中药材销售管理系统」后重新运行本脚本。
    pause
    exit /b 1
)

echo [3/4] 创建快捷方式...
REM 桌面快捷方式
powershell -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('Desktop') + '\中药材销售管理系统.lnk'); $s.TargetPath = '%INSTALL_DIR%\%EXE_NAME%'; $s.WorkingDirectory = '%INSTALL_DIR%'; $s.Description = '中药材销售管理系统'; $s.Save()"
REM 当前用户开始菜单快捷方式
powershell -Command "$ws = New-Object -ComObject WScript.Shell; $s = $ws.CreateShortcut([Environment]::GetFolderPath('StartMenu') + '\Programs\中药材销售管理系统.lnk'); $s.TargetPath = '%INSTALL_DIR%\%EXE_NAME%'; $s.WorkingDirectory = '%INSTALL_DIR%'; $s.Description = '中药材销售管理系统'; $s.Save()"

echo [4/4] 写入当前用户卸载信息...
REM 注册到「安装的应用」（HKCU，仅当前用户，无需管理员）
powershell -Command "$key = 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\中药材销售管理系统'; New-Item -Path $key -Force | Out-Null; Set-ItemProperty -Path $key -Name 'DisplayName' -Value '中药材销售管理系统'; Set-ItemProperty -Path $key -Name 'DisplayVersion' -Value '1.20.0'; Set-ItemProperty -Path $key -Name 'Publisher' -Value '东方本草'; Set-ItemProperty -Path $key -Name 'InstallLocation' -Value '%INSTALL_DIR%'; Set-ItemProperty -Path $key -Name 'DisplayIcon' -Value '%INSTALL_DIR%\%EXE_NAME%'; Set-ItemProperty -Path $key -Name 'UninstallString' -Value 'cmd /c \"%~dp0uninstall.bat\"'"

echo.
echo ============================================
echo   安装完成！
echo ============================================
echo.
echo   安装路径: %INSTALL_DIR%
echo   桌面/开始菜单快捷方式已创建
echo.
echo   数据存储: %%APPDATA%%\com.medicine.system\
echo.
echo   提示：若此前安装过旧版（perMachine 管理员安装），
echo   卸载旧版需要管理员权限，可按应用内启动提示操作。
echo.
pause
