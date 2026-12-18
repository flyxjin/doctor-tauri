// 库入口：注册插件、状态与 Tauri commands
mod backup;
mod commands;
mod compatibility;
mod db;
mod models;
mod security;
mod updater;

use db::DbState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_opener::init())
        // 窗口位置/尺寸记忆：退出时保存，下次启动恢复
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .setup(|app| {
            // 解析用户数据目录并创建数据库文件 medicine_system.db
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("无法获取应用数据目录: {e}"))?;
            std::fs::create_dir_all(&app_data_dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
            let db_path = app_data_dir.join("medicine_system.db");

            // 初始化数据库连接（单例，由 Tauri State 管理）
            let db_state = DbState::new(&db_path)?;
            // 执行所有编译期嵌入的迁移文件（幂等，由 schema_migrations 表追踪）
            db_state.run_migrations()?;

            // 每日首次启动自动备份（当天无任何备份时静默创建；失败不阻塞启动）
            {
                let conn = db_state.lock()?;
                backup::auto_backup_if_needed(&app_data_dir, &conn);
            }

            app.manage(db_state);
            // 周期性自动备份：每 6 小时检查一次（首次跳过，避免与启动备份重复）；
            // 必须在 manage 之后调用，任务内部通过 app_handle.try_state::<DbState>() 取连接。
            backup::start_auto_backup_scheduler(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // 药材管理
            commands::medicine::list_medicines,
            commands::medicine::get_medicine,
            commands::medicine::create_medicine,
            commands::medicine::update_medicine,
            commands::medicine::delete_medicine,
            // 库存管理
            commands::inventory::list_inventory,
            commands::inventory::update_stock,
            commands::inventory::adjust_stock,
            commands::inventory::list_inventory_history,
            commands::inventory::list_expiring_batches,
            commands::inventory::update_inventory_price,
            commands::inventory::batch_update_price,
            // 处方管理
            commands::prescription::list_prescriptions,
            commands::prescription::create_prescription,
            commands::prescription::delete_prescription,
            // 客户管理
            commands::patient::list_patients,
            commands::patient::get_patient,
            commands::patient::create_patient,
            commands::patient::update_patient,
            commands::patient::delete_patient,
            commands::patient::get_patient_prescriptions,
            commands::patient::get_patient_statistics,
            // 应用设置与我的方剂
            commands::settings::get_app_settings,
            commands::settings::set_app_setting,
            commands::settings::list_my_templates,
            commands::settings::save_my_template,
            commands::settings::delete_my_template,
            commands::settings::is_fresh_install,
            // 收款与日结
            commands::payment::record_payment,
            commands::payment::void_payment,
            commands::payment::get_daily_settlement,
            commands::payment::finalize_daily_settlement,
            // 统计与看板
            commands::stats::get_dashboard_data,
            commands::stats::get_statistics,
            commands::stats::get_doctor_stats,
            // 配伍禁忌（开方域的薄封装）
            commands::prescription::check_compatibility,
            // 批量导入 / 导出
            commands::import_export::batch_import_medicines,
            commands::import_export::export_medicines_csv,
            commands::import_export::download_import_template,
            commands::import_export::save_text_to_downloads,
            // 操作日志
            commands::logs::list_operation_logs,
            // 打印处方
            commands::prescription::generate_prescription_html,
            // 数据备份与恢复
            commands::backup::create_backup,
            commands::backup::list_backups,
            commands::backup::restore_backup,
            commands::backup::delete_backup,
            // 数据安全（应用锁）
            security::security_get_status,
            security::security_setup_lock,
            security::security_verify_lock,
            security::security_recover_lock,
            security::security_disable_lock,
            security::security_change_pin,
            // 自动更新
            updater::check_for_update,
            updater::download_update,
            updater::install_update,
            updater::check_and_download_silently,
            // 旧版（perMachine）安装迁移
            updater::detect_legacy_install,
            updater::open_uninstall_panel,
        ])
        .run(tauri::generate_context!())
        .expect("运行 Tauri 应用时发生错误");
}
