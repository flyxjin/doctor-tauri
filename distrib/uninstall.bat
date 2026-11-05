@echo off
chcp 65001 >nul
title 中药材销售管理系统 - 卸载程序（免管理员）

echo ============================================
echo   中药材销售管理系统 - 卸载脚本
echo ============================================
echo   仅清理当前用户安装的程序文件与快捷方式，
echo   不删除业务数据（数据库/备份）。
echo ============================================
echo.

set "INSTALL_DIR=%LOCALAPPDATA%\中药材销售管理系统"
set "EXE_NAME=medicine-system.exe"

echo [1/4] 关闭运行中的程序...
taskkill /F /IM %EXE_NAME% >nul 2>&1

echo [2/4] 删除程序文件...
if exist "%INSTALL_DIR%" rmdir /s /q "%INSTALL_DIR%"

echo [3/4] 删除当前用户快捷方式...
del /q "%USERPROFILE%\Desktop\中药材销售管理系统.lnk" >nul 2>&1
del /q "%APPDATA%\Microsoft\Windows\Start Menu\Programs\中药材销售管理系统.lnk" >nul 2>&1

echo [4/4] 清理当前用户注册表卸载入口...
reg delete "HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\中药材销售管理系统" /f >nul 2>&1

echo.
echo ============================================
echo   卸载完成！
echo ============================================
echo.
echo   程序文件与快捷方式已删除（当前用户）。
echo   业务数据保留在: %%APPDATA%%\com.medicine.system\
echo   （含数据库、加密备份，如需彻底清除请手动删除该目录）
echo.
echo   提示：若系统里还注册有旧版（perMachine 管理员安装，
echo   HKLM 登记），请到「设置 → 应用 → 安装的应用」中卸载，
echo   该操作需要管理员权限。
echo.
pause
