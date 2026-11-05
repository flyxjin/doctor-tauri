// 数据安全：应用锁（PIN 门禁）与备份文件加密（Windows DPAPI）
//
// 应用锁：
// - PIN 不存明文：PBKDF2-HMAC-SHA256（16 字节随机盐 + 12 万轮迭代）后存 app_settings；
// - 连续输错 5 次锁定 5 分钟，锁定截止时间持久化到 app_settings，重启应用无法绕过；
// - PIN 修改/关闭入口都复用同一条校验路径，暴力尝试同样计入锁定。
//
// 备份加密：
// - 使用 Windows DPAPI（CryptProtectData）按当前 Windows 账户加密备份文件，
//   备份文件被拷贝到其他电脑/其他账户时无法解密；
// - 明文 SHA256 在加密前计算并写入清单，还原时先解密再校验，完整性口径不变。

use crate::commands::log_operation;
use crate::db::DbState;
use crate::models::{LockVerifyResult, SecurityStatus};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::Sha256;
use tauri::State;

// ==================== PIN 哈希（PBKDF2-HMAC-SHA256） ====================

/// PBKDF2 迭代次数。本地单用户场景，取 12 万轮在低配诊所电脑上校验耗时
/// 仍在 100ms 量级，足以抬高离线爆破成本。
pub const PBKDF2_ITERATIONS: u32 = 120_000;
const SALT_LEN: usize = 16;
const HASH_LEN: usize = 32;

/// 应用锁相关 app_settings 键（v1.14.0，无需新迁移：app_settings 为 KV 表）
const KEY_PIN_SALT: &str = "lock_pin_salt";
const KEY_PIN_HASH: &str = "lock_pin_hash";
/// 恢复码：启用锁时生成 8 位恢复码（仅展示一次），忘记 PIN 时凭其重置应用锁
const KEY_RECOVERY_SALT: &str = "lock_recovery_salt";
const KEY_RECOVERY_HASH: &str = "lock_recovery_hash";
const KEY_FAILED_COUNT: &str = "lock_failed_count";
const KEY_LOCKED_UNTIL: &str = "lock_locked_until";

/// 备份加密开关的 app_settings 键（"0" 关闭，其余/缺省开启）
pub const KEY_BACKUP_ENCRYPTED: &str = "backup_encrypted";

/// 连续输错上限与锁定时长
pub const MAX_FAILED_ATTEMPTS: u32 = 5;
pub const LOCKOUT_SECONDS: i64 = 300;

/// PIN 规则：4~12 位数字（诊所场景常见的快捷长度，拒绝空 PIN 与弱格式）
fn validate_pin(pin: &str) -> Result<String, String> {
    let p = pin.trim();
    if p.len() < 4 || p.len() > 12 {
        return Err("PIN 码长度需为 4~12 位".to_string());
    }
    if !p.chars().all(|c| c.is_ascii_digit()) {
        return Err("PIN 码只能包含数字".to_string());
    }
    Ok(p.to_string())
}

fn random_salt() -> Result<[u8; SALT_LEN], String> {
    let mut buf = [0u8; SALT_LEN];
    getrandom::getrandom(&mut buf).map_err(|e| format!("生成随机盐失败: {e}"))?;
    Ok(buf)
}

/// 常数时间比较，避免哈希比对暴露时序信息
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(hex: &str) -> Result<Vec<u8>, String> {
    if hex.len() % 2 != 0 {
        return Err("十六进制串长度非法".to_string());
    }
    (0..hex.len() / 2)
        .map(|i| {
            u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
                .map_err(|e| format!("十六进制解析失败: {e}"))
        })
        .collect()
}

/// 计算 PBKDF2-HMAC-SHA256 派生哈希
fn derive_hash(pin: &str, salt: &[u8]) -> [u8; HASH_LEN] {
    let mut out = [0u8; HASH_LEN];
    pbkdf2::pbkdf2_hmac::<Sha256>(pin.as_bytes(), salt, PBKDF2_ITERATIONS, &mut out);
    out
}

/// 哈希一个 PIN，返回 (盐 hex, 哈希 hex)
pub fn hash_pin(pin: &str) -> Result<(String, String), String> {
    let pin = validate_pin(pin)?;
    let salt = random_salt()?;
    let hash = derive_hash(&pin, &salt);
    Ok((to_hex(&salt), to_hex(&hash)))
}

/// 校验 PIN 是否与 (盐, 期望哈希) 匹配
pub fn verify_pin(pin: &str, salt_hex: &str, expected_hash_hex: &str) -> Result<bool, String> {
    let salt = from_hex(salt_hex)?;
    let expected = from_hex(expected_hash_hex)?;
    let mut input = [0u8; HASH_LEN];
    let pin = validate_pin(pin)?;
    pbkdf2::pbkdf2_hmac::<Sha256>(pin.as_bytes(), &salt, PBKDF2_ITERATIONS, &mut input);
    // 哈希长度不一致直接判否（正常数据恒为 32 字节）
    Ok(constant_time_eq(&input, &expected))
}

// ==================== Windows DPAPI 备份加密 ====================

/// DPAPI blob 固定前缀：版本 01 00 00 00 + 提供者 GUID
/// {df9d8cd0-1501-11d1-8c7a-00c04fc297eb}
pub const DPAPI_MAGIC: [u8; 20] = [
    0x01, 0x00, 0x00, 0x00, 0xD0, 0x8C, 0x9D, 0xDF, 0x01, 0x15, 0xD1, 0x11, 0x8C, 0x7A, 0x00, 0xC0,
    0x4F, 0xC2, 0x97, 0xEB,
];

/// 是否为 DPAPI 加密数据（用于无清单时识别旧加密备份）
pub fn is_dpapi_blob(data: &[u8]) -> bool {
    data.len() > DPAPI_MAGIC.len() && data[..DPAPI_MAGIC.len()] == DPAPI_MAGIC
}

/// 用当前 Windows 账户派生密钥加密数据（无附加熵，密钥完全由账户凭据决定）
#[cfg(windows)]
pub fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};

    // CRYPTPROTECT_UI_FORBIDDEN：禁止 DPAPI 弹出任何 UI（后端静默加密）
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(), // 描述字符串可空
            std::ptr::null(), // 无附加熵
            std::ptr::null(),
            std::ptr::null(), // 无提示结构
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err("DPAPI 加密失败".to_string());
    }
    let encrypted =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    // 输出缓冲区由 DPAPI 在进程堆上分配，必须 LocalFree 释放
    if !output.pbData.is_null() {
        unsafe { LocalFree(output.pbData as _) };
    }
    Ok(encrypted)
}

#[cfg(not(windows))]
pub fn dpapi_protect(_plain: &[u8]) -> Result<Vec<u8>, String> {
    Err("备份加密仅支持 Windows 平台".to_string())
}

/// 解密 DPAPI 数据；密钥不匹配（换电脑/换 Windows 账户/文件损坏）时返回错误
#[cfg(windows)]
pub fn dpapi_unprotect(blob: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

    if !is_dpapi_blob(blob) {
        return Err("该文件不是有效的加密备份（缺少 DPAPI 密文头）".to_string());
    }

    let input = CRYPT_INTEGER_BLOB {
        cbData: blob.len() as u32,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let mut descr: *mut u16 = std::ptr::null_mut();
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            &mut descr,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(
            "无法解密该备份：密钥与当前 Windows 账户不匹配（备份可能来自其他电脑或账户）"
                .to_string(),
        );
    }
    let plain =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    if !output.pbData.is_null() {
        unsafe { LocalFree(output.pbData as _) };
    }
    if !descr.is_null() {
        unsafe { LocalFree(descr as _) };
    }
    Ok(plain)
}

#[cfg(not(windows))]
pub fn dpapi_unprotect(_blob: &[u8]) -> Result<Vec<u8>, String> {
    Err("备份加密仅支持 Windows 平台".to_string())
}

// ==================== app_settings KV 读写 ====================

fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT value FROM app_settings WHERE key = ?1",
        params![key],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(|e| format!("读取设置 {key} 失败: {e}"))
}

fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )
    .map_err(|e| format!("写入设置 {key} 失败: {e}"))?;
    Ok(())
}

/// 备份加密是否开启（默认开启：安全默认，明文备份需显式关闭）
pub fn backup_encryption_enabled(conn: &Connection) -> Result<bool, String> {
    Ok(get_setting(conn, KEY_BACKUP_ENCRYPTED)?
        .map(|v| v != "0")
        .unwrap_or(true))
}

// ==================== 应用锁状态机 ====================

/// 是否已配置应用锁（存在盐与哈希即视为已启用）
pub fn lock_is_configured(conn: &Connection) -> Result<bool, String> {
    let salt = get_setting(conn, KEY_PIN_SALT)?;
    let hash = get_setting(conn, KEY_PIN_HASH)?;
    Ok(
        salt.map(|v| !v.is_empty()).unwrap_or(false)
            && hash.map(|v| !v.is_empty()).unwrap_or(false),
    )
}

/// 当前锁定保护剩余秒数（0 = 未处于锁定中）
pub fn lock_remaining_lockout(conn: &Connection) -> Result<i64, String> {
    let until: i64 = get_setting(conn, KEY_LOCKED_UNTIL)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let now = chrono::Utc::now().timestamp();
    Ok((until - now).max(0))
}

fn failed_count(conn: &Connection) -> Result<u32, String> {
    Ok(get_setting(conn, KEY_FAILED_COUNT)?
        .and_then(|v| v.parse().ok())
        .unwrap_or(0))
}

/// 读取应用锁状态（启动门禁与设置页共用）
pub fn lock_status(conn: &Connection) -> Result<SecurityStatus, String> {
    Ok(SecurityStatus {
        enabled: lock_is_configured(conn)?,
        locked_seconds: lock_remaining_lockout(conn)?,
        failed_count: failed_count(conn)?,
    })
}

/// 设置/更换 PIN（调用方需已完成旧 PIN 校验）
///
/// 首次启用时生成 8 位恢复码并返回（明文只在此时展示一次，落库的是 PBKDF2 哈希）；
/// 更换 PIN 沿用原恢复码，返回空串。
pub fn lock_setup(conn: &Connection, pin: &str) -> Result<String, String> {
    let (salt_hex, hash_hex) = hash_pin(pin)?;
    set_setting(conn, KEY_PIN_SALT, &salt_hex)?;
    set_setting(conn, KEY_PIN_HASH, &hash_hex)?;
    set_setting(conn, KEY_FAILED_COUNT, "0")?;
    set_setting(conn, KEY_LOCKED_UNTIL, "0")?;

    let has_recovery = get_setting(conn, KEY_RECOVERY_HASH)?
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    if has_recovery {
        return Ok(String::new());
    }
    let recovery: String = {
        let mut digits = [0u8; 8];
        getrandom::getrandom(&mut digits).map_err(|e| format!("生成恢复码失败: {e}"))?;
        digits.iter().map(|b| char::from(b'0' + (b % 10))).collect()
    };
    let (rec_salt, rec_hash) = hash_pin(&recovery)?;
    set_setting(conn, KEY_RECOVERY_SALT, &rec_salt)?;
    set_setting(conn, KEY_RECOVERY_HASH, &rec_hash)?;
    Ok(recovery)
}

/// 清除应用锁（含恢复码）
pub fn lock_clear(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "DELETE FROM app_settings WHERE key IN (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            KEY_PIN_SALT,
            KEY_PIN_HASH,
            KEY_RECOVERY_SALT,
            KEY_RECOVERY_HASH,
            KEY_FAILED_COUNT,
            KEY_LOCKED_UNTIL
        ],
    )
    .map_err(|e| format!("清除应用锁失败: {e}"))?;
    Ok(())
}

/// 校验 PIN 并维护失败计数/锁定状态。无论对错都以 Ok(LockVerifyResult) 返回，
/// 仅系统级故障（读库失败等）走 Err。
pub fn lock_verify(conn: &Connection, pin: &str) -> Result<LockVerifyResult, String> {
    if !lock_is_configured(conn)? {
        return Err("应用锁未启用".to_string());
    }

    // 锁定保护中：一律拒绝，且不消耗新尝试
    let remaining_lock = lock_remaining_lockout(conn)?;
    if remaining_lock > 0 {
        return Ok(locked_result(remaining_lock));
    }

    let salt_hex = get_setting(conn, KEY_PIN_SALT)?.unwrap_or_default();
    let hash_hex = get_setting(conn, KEY_PIN_HASH)?.unwrap_or_default();
    // PIN 格式非法视同输错（防止用格式绕过计数）
    let passed = verify_pin(pin, &salt_hex, &hash_hex).unwrap_or(false);
    verify_with_counter(conn, passed)
}

/// 校验恢复码（忘记 PIN 的重置入口）。失败计数与 PIN 共用：
/// 对 PIN 或恢复码的暴力尝试都推进同一条锁定状态。
pub fn lock_verify_recovery(conn: &Connection, code: &str) -> Result<LockVerifyResult, String> {
    if !lock_is_configured(conn)? {
        return Err("应用锁未启用".to_string());
    }
    let remaining_lock = lock_remaining_lockout(conn)?;
    if remaining_lock > 0 {
        return Ok(locked_result(remaining_lock));
    }
    let salt_hex = get_setting(conn, KEY_RECOVERY_SALT)?.unwrap_or_default();
    let hash_hex = get_setting(conn, KEY_RECOVERY_HASH)?.unwrap_or_default();
    let passed = verify_pin(code, &salt_hex, &hash_hex).unwrap_or(false);
    verify_with_counter(conn, passed)
}

/// 锁定中统一的拒绝结果
fn locked_result(remaining: i64) -> LockVerifyResult {
    LockVerifyResult {
        unlocked: false,
        message: format!("错误次数过多，已临时锁定，请等待 {remaining} 秒后重试"),
        remaining_attempts: 0,
        locked_seconds: remaining,
    }
}

/// 依据本次校验结果维护失败计数与锁定状态
fn verify_with_counter(conn: &Connection, passed: bool) -> Result<LockVerifyResult, String> {
    if passed {
        set_setting(conn, KEY_FAILED_COUNT, "0")?;
        set_setting(conn, KEY_LOCKED_UNTIL, "0")?;
        return Ok(LockVerifyResult {
            unlocked: true,
            message: "解锁成功".to_string(),
            remaining_attempts: MAX_FAILED_ATTEMPTS,
            locked_seconds: 0,
        });
    }

    // 输错：累加计数；达到上限则触发锁定并重新计数
    let count = failed_count(conn)? + 1;
    if count >= MAX_FAILED_ATTEMPTS {
        let until = chrono::Utc::now().timestamp() + LOCKOUT_SECONDS;
        set_setting(conn, KEY_LOCKED_UNTIL, &until.to_string())?;
        set_setting(conn, KEY_FAILED_COUNT, "0")?;
        return Ok(LockVerifyResult {
            unlocked: false,
            message: format!("连续错误 {MAX_FAILED_ATTEMPTS} 次，应用已锁定 {LOCKOUT_SECONDS} 秒"),
            remaining_attempts: 0,
            locked_seconds: LOCKOUT_SECONDS,
        });
    }
    set_setting(conn, KEY_FAILED_COUNT, &count.to_string())?;
    let left = MAX_FAILED_ATTEMPTS - count;
    Ok(LockVerifyResult {
        unlocked: false,
        message: format!("PIN 码错误，还可尝试 {left} 次"),
        remaining_attempts: left,
        locked_seconds: 0,
    })
}

// ==================== Tauri 命令 ====================

/// 查询应用锁状态（启动门禁用，任何页面加载前先调用）
#[tauri::command]
pub fn security_get_status(state: State<'_, DbState>) -> Result<SecurityStatus, String> {
    let conn = state.lock()?;
    lock_status(&conn)
}

/// 启用应用锁（设置 PIN）
///
/// 返回 8 位恢复码（仅首次启用时生成，明文只展示这一次）；更换 PIN 返回空串。
/// 已启用时拒绝裸设置：改 PIN 必须走 `security_change_pin`（验旧 PIN）、
/// 关闭必须走 `security_disable_lock`——否则该命令会成为绕过校验直接换锁的后门。
#[tauri::command]
pub fn security_setup_lock(pin: String, state: State<'_, DbState>) -> Result<String, String> {
    let conn = state.lock()?;
    security_setup_lock_impl(&conn, &pin)
}

/// security_setup_lock 的可测核心
pub(crate) fn security_setup_lock_impl(conn: &Connection, pin: &str) -> Result<String, String> {
    if lock_is_configured(conn)? {
        return Err("应用锁已启用，请使用「修改 PIN」功能（需验证当前 PIN）".to_string());
    }
    let recovery = lock_setup(conn, pin)?;
    if recovery.is_empty() {
        log_operation(conn, "UPDATE", "security", 0, "修改应用锁 PIN")?;
    } else {
        log_operation(conn, "UPDATE", "security", 0, "启用应用锁（设置 PIN 门禁）")?;
    }
    Ok(recovery)
}

/// 校验 PIN（解锁界面调用）
#[tauri::command]
pub fn security_verify_lock(
    pin: String,
    state: State<'_, DbState>,
) -> Result<LockVerifyResult, String> {
    let conn = state.lock()?;
    lock_verify(&conn, &pin)
}

/// 通过恢复码重置应用锁（忘记 PIN 的唯一应用内入口；恢复码错误同样计入锁定）
#[tauri::command]
pub fn security_recover_lock(code: String, state: State<'_, DbState>) -> Result<(), String> {
    let conn = state.lock()?;
    let result = lock_verify_recovery(&conn, &code)?;
    if !result.unlocked {
        return Err(result.message);
    }
    lock_clear(&conn)?;
    log_operation(&conn, "DELETE", "security", 0, "通过恢复码重置应用锁")?;
    Ok(())
}

/// 关闭应用锁（需先通过当前 PIN 校验，校验计入锁定状态）
#[tauri::command]
pub fn security_disable_lock(pin: String, state: State<'_, DbState>) -> Result<(), String> {
    let conn = state.lock()?;
    let result = lock_verify(&conn, &pin)?;
    if !result.unlocked {
        return Err(result.message);
    }
    lock_clear(&conn)?;
    log_operation(&conn, "DELETE", "security", 0, "关闭应用锁")?;
    Ok(())
}

/// 修改 PIN（旧 PIN 校验计入锁定状态）
#[tauri::command]
pub fn security_change_pin(
    old_pin: String,
    new_pin: String,
    state: State<'_, DbState>,
) -> Result<(), String> {
    let conn = state.lock()?;
    let result = lock_verify(&conn, &old_pin)?;
    if !result.unlocked {
        return Err(result.message);
    }
    lock_setup(&conn, &new_pin)?;
    log_operation(&conn, "UPDATE", "security", 0, "修改应用锁 PIN")?;
    Ok(())
}

// ==================== 单元测试 ====================

#[cfg(test)]
mod tests {
    use super::*;

    /// 建一张仅含 app_settings + operation_logs 的内存库（锁逻辑依赖这两张表）
    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE app_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL DEFAULT '');
             CREATE TABLE operation_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                operation_type TEXT NOT NULL,
                target_type TEXT NOT NULL,
                target_id INTEGER NOT NULL,
                operator TEXT DEFAULT '',
                details TEXT DEFAULT '',
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
             );",
        )
        .unwrap();
        conn
    }

    #[test]
    fn test_pin_hash_verify_roundtrip() {
        let (salt, hash) = hash_pin("246810").expect("合法 PIN 应可哈希");
        assert_eq!(salt.len(), SALT_LEN * 2, "盐应为 16 字节十六进制");
        assert_eq!(hash.len(), HASH_LEN * 2);
        assert!(verify_pin("246810", &salt, &hash).unwrap());
        assert!(!verify_pin("246811", &salt, &hash).unwrap());
        // 相同 PIN 两次哈希盐不同，哈希也不同（防彩虹表）
        let (salt2, hash2) = hash_pin("246810").unwrap();
        assert_ne!(salt, salt2);
        assert_ne!(hash, hash2);
    }

    #[test]
    fn test_pin_validation() {
        assert!(hash_pin("").is_err(), "空 PIN 应拒绝");
        assert!(hash_pin("123").is_err(), "短于 4 位应拒绝");
        assert!(hash_pin("1234567890123").is_err(), "长于 12 位应拒绝");
        assert!(hash_pin("12ab").is_err(), "非数字应拒绝");
        assert!(hash_pin(" 1357 ").is_ok(), "首尾空白应被裁剪后接受");
        assert!(hash_pin("13579").is_ok(), "5 位数字应接受");
    }

    #[test]
    fn test_lock_setup_verify_clear_flow() {
        let conn = test_conn();
        assert!(!lock_is_configured(&conn).unwrap(), "初始应未配置");

        lock_setup(&conn, "952741").unwrap();
        assert!(lock_is_configured(&conn).unwrap());

        let ok = lock_verify(&conn, "952741").unwrap();
        assert!(ok.unlocked, "正确 PIN 应解锁");

        let bad = lock_verify(&conn, "000000").unwrap();
        assert!(!bad.unlocked);
        assert_eq!(bad.remaining_attempts, MAX_FAILED_ATTEMPTS - 1);
        assert_eq!(bad.locked_seconds, 0, "未达上限不应锁定");

        lock_clear(&conn).unwrap();
        assert!(!lock_is_configured(&conn).unwrap(), "清除后应未配置");
    }

    #[test]
    fn test_lock_lockout_after_max_attempts() {
        let conn = test_conn();
        lock_setup(&conn, "111111").unwrap();

        // 连续输错 4 次：均未锁定
        for i in 1..MAX_FAILED_ATTEMPTS {
            let r = lock_verify(&conn, "222222").unwrap();
            assert!(!r.unlocked);
            assert_eq!(
                r.remaining_attempts,
                MAX_FAILED_ATTEMPTS - i,
                "第 {i} 次失败后剩余次数"
            );
            assert_eq!(lock_remaining_lockout(&conn).unwrap(), 0);
        }

        // 第 5 次：触发锁定
        let r = lock_verify(&conn, "222222").unwrap();
        assert!(!r.unlocked);
        assert_eq!(r.locked_seconds, LOCKOUT_SECONDS);
        assert!(lock_remaining_lockout(&conn).unwrap() > 0, "锁定应持久化");

        // 锁定期间即使 PIN 正确也拒绝
        let r = lock_verify(&conn, "111111").unwrap();
        assert!(!r.unlocked, "锁定期间正确 PIN 也应被拒绝");
        assert_eq!(r.locked_seconds, LOCKOUT_SECONDS);
    }

    #[test]
    fn test_lock_success_resets_counter() {
        let conn = test_conn();
        lock_setup(&conn, "8888").unwrap();
        lock_verify(&conn, "0000").unwrap(); // 错 1 次
        let r = lock_verify(&conn, "8888").unwrap();
        assert!(r.unlocked);
        assert_eq!(failed_count(&conn).unwrap(), 0, "成功后计数应清零");
    }

    #[test]
    fn test_recovery_code_flow() {
        let conn = test_conn();
        let recovery = lock_setup(&conn, "246810").unwrap();
        assert_eq!(recovery.len(), 8, "恢复码应为 8 位");
        assert!(
            recovery.chars().all(|c| c.is_ascii_digit()),
            "恢复码应为纯数字: {recovery}"
        );

        // 恢复码不能当 PIN 用（各自独立哈希）
        assert!(!lock_verify(&conn, &recovery).unwrap().unlocked);

        // 更换 PIN 沿用恢复码
        assert_eq!(
            lock_setup(&conn, "135790").unwrap(),
            "",
            "换 PIN 不应重发恢复码"
        );
        let r = lock_verify_recovery(&conn, &recovery).unwrap();
        assert!(r.unlocked, "旧恢复码应仍可用");

        // 通过恢复码重置后应用锁整体清除
        let ok = lock_verify_recovery(&conn, &recovery).unwrap();
        assert!(ok.unlocked);
        lock_clear(&conn).unwrap();
        assert!(!lock_is_configured(&conn).unwrap());
    }

    #[test]
    fn test_recovery_wrong_code_counts_toward_lockout() {
        let conn = test_conn();
        lock_setup(&conn, "246810").unwrap();
        // 恢复码错误同样推进失败计数（与 PIN 共用计数）
        for _ in 0..MAX_FAILED_ATTEMPTS {
            let r = lock_verify_recovery(&conn, "00000000").unwrap();
            assert!(!r.unlocked);
        }
        assert!(
            lock_remaining_lockout(&conn).unwrap() > 0,
            "恢复码连错 5 次应触发锁定"
        );
    }

    /// 已启用应用锁时，setup 命令必须拒绝裸设置（否则成为绕过旧 PIN 的换锁后门）
    #[test]
    fn test_setup_lock_rejects_when_already_configured() {
        let conn = test_conn();
        lock_setup(&conn, "111111").unwrap();
        let err = security_setup_lock_impl(&conn, "222222").expect_err("已启用时 setup 应被拒绝");
        assert!(err.contains("修改 PIN"), "错误信息应引导走修改 PIN: {err}");
        // 原 PIN 不受影响
        assert!(lock_verify(&conn, "111111").unwrap().unlocked);
        assert!(!lock_verify(&conn, "222222").unwrap().unlocked);

        // 未配置时 setup 正常启用并返回恢复码
        let conn2 = test_conn();
        let recovery = security_setup_lock_impl(&conn2, "333333").unwrap();
        assert_eq!(recovery.len(), 8, "首次启用应返回 8 位恢复码");
    }

    #[test]
    fn test_backup_encryption_default_on() {
        let conn = test_conn();
        assert!(
            backup_encryption_enabled(&conn).unwrap(),
            "备份加密应默认开启"
        );
        set_setting(&conn, KEY_BACKUP_ENCRYPTED, "0").unwrap();
        assert!(!backup_encryption_enabled(&conn).unwrap());
        set_setting(&conn, KEY_BACKUP_ENCRYPTED, "1").unwrap();
        assert!(backup_encryption_enabled(&conn).unwrap());
    }

    #[test]
    fn test_is_dpapi_blob() {
        assert!(!is_dpapi_blob(&[]));
        assert!(!is_dpapi_blob(b"SQLite format 3\0"));
        assert!(!is_dpapi_blob(&DPAPI_MAGIC[..10]), "不完整前缀不算 blob");
        let mut fake = DPAPI_MAGIC.to_vec();
        fake.extend_from_slice(b"payload");
        assert!(is_dpapi_blob(&fake));
    }

    /// DPAPI 往返与篡改检测（仅 Windows；锁定逻辑测试已覆盖平台无关部分）
    #[cfg(windows)]
    #[test]
    fn test_dpapi_roundtrip_and_tamper() {
        let plain: &[u8] = b"SQLite format 3\0test payload \xe4\xb8\xad\xe8\x8d\xaf";
        let blob = dpapi_protect(plain).expect("DPAPI 加密应成功");
        assert!(is_dpapi_blob(&blob), "密文应带 DPAPI 魔数");
        assert_ne!(blob, plain);
        let round = dpapi_unprotect(&blob).expect("DPAPI 解密应成功");
        assert_eq!(round, plain);

        // 篡改密文尾部：解密必须失败（完整性校验由 DPAPI 内建）
        let mut tampered = blob.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(
            dpapi_unprotect(&tampered).is_err(),
            "被篡改的密文应解密失败"
        );

        // 拒绝非 DPAPI 数据
        assert!(dpapi_unprotect(b"not a dpapi blob at all").is_err());
    }
}
