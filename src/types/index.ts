// TypeScript 类型定义：与 Rust src/models.rs 一一对应

export interface Medicine {
  id: number | null;
  name: string;
  alias?: string;
  category?: string;
  nature?: string;
  taste?: string;
  meridian?: string;
  efficacy?: string;
  indications?: string;
  usage?: string;
  dosage?: string;
  contraindication?: string;
  notes?: string;
  created_at?: string | null;
  updated_at?: string | null;
}

export interface Inventory {
  id: number | null;
  medicine_id: number;
  /** 批次号（008 迁移新增；空字符串表示默认批次） */
  batch_no: string;
  /** 生产日期 YYYY-MM-DD（可为空） */
  production_date?: string | null;
  /** 效期 YYYY-MM-DD（可为空） */
  expiry_date?: string | null;
  quantity: number;
  unit: string;
  /** 单价（整数分，1 元 = 100 分） */
  price_cents: number;
  min_stock: number;
  notes?: string;
  created_at?: string | null;
  updated_at?: string | null;
  // 联表补充字段
  medicine_name?: string;
  category?: string;
}

export interface Prescription {
  id: number | null;
  /** 关联患者档案 id（历史数据/重名/手输姓名时为 null，仍按姓名关联） */
  patient_id?: number | null;
  patient_name: string;
  patient_age?: number | null;
  patient_gender: string;
  diagnosis: string;
  /** 帖数：total_amount 与库存出库均按 单帖用量 × 帖数 计算，历史数据为 1 */
  dosage_count?: number;
  /** 煎服法/用法说明（如"水煎服，每日一剂，分早晚两次温服"） */
  usage_method?: string;
  /** 复诊提醒天数（开方后 N 天应复诊；null/undefined = 未设置，历史数据为 null） */
  follow_up_days?: number | null;
  /** 处方总金额（整数分） */
  total_amount_cents: number;
  created_by: string;
  created_at?: string | null;
}

export interface PrescriptionItem {
  id?: number | null;
  prescription_id?: number | null;
  medicine_id: number;
  medicine_name: string;
  quantity: number;
  unit: string;
  /** 单价（整数分） */
  price_cents: number;
  /** 金额（整数分） */
  amount_cents: number;
  /** 扣减的批次 ID（008 迁移新增；删除处方时按此精确回扣） */
  batch_id?: number | null;
}

export interface CreatePrescriptionInput extends Prescription {
  items: PrescriptionItem[];
  /**
   * 配伍禁忌/过敏冲突的强制二次确认标记（后端 Option<bool>）。
   * 存在冲突时前端必须弹窗让用户勾选复核并传 true，否则后端拒绝保存。
   */
  force_confirm?: boolean | null;
}

export interface PrescriptionWithItems extends Prescription {
  items: PrescriptionItem[];
  /** 收款记录 id（null/undefined = 从未收款） */
  payment_id?: number | null;
  /** 收款方式（cash/wechat/alipay/transfer/other） */
  payment_method?: string | null;
  /** 收款状态：'ok'=已收、'void'=已作废（回到待收，可重新收款）、null/undefined=未收款 */
  payment_status?: string | null;
}

export interface InventoryHistory {
  id: number | null;
  medicine_id: number;
  medicine_name: string;
  type: string;
  quantity: number;
  /** 单价（整数分；无价格信息时为 null） */
  price_cents?: number | null;
  /** 金额（整数分；无价格信息时为 null） */
  total_amount_cents?: number | null;
  operator?: string;
  notes?: string;
  created_at?: string | null;
  /** 关联批次 ID（008 迁移新增；按批次追溯） */
  batch_id?: number | null;
}

/** 效期预警批次（008 迁移新增） */
export interface ExpiringBatch {
  id: number;
  medicine_id: number;
  medicine_name: string;
  batch_no: string;
  expiry_date: string;
  quantity: number;
  unit: string;
  /** 单价（整数分） */
  price_cents: number;
}

export interface OperationLog {
  id: number | null;
  operation_type: string;
  target_type: string;
  target_id: number;
  operator?: string;
  details?: string;
  created_at?: string | null;
}

// ==================== 看板与统计 ====================

export interface CompatibilityConflict {
  medicine1: string;
  medicine2: string;
  description: string;
}

export interface LowStockItem {
  medicine_id: number;
  medicine_name: string;
  quantity: number;
  min_stock: number;
  unit: string;
}

export interface DashboardDailyTrend {
  date: string;
  /** 营收（整数分） */
  revenue_cents: number;
  prescription_count: number;
}

/** 看板「今日应复诊」条目：按患者最新一张处方的复诊提醒口径计算 */
export interface FollowUpItem {
  prescription_id: number;
  patient_id?: number | null;
  patient_name: string;
  diagnosis: string;
  /** 开方时设定的复诊天数 */
  follow_up_days: number;
  /** 应诊日期（本地日期 YYYY-MM-DD = 开方日 + N 天） */
  due_date: string;
  /** 距应诊日已过天数（0 = 今天应诊，>0 = 已逾期） */
  overdue_days: number;
}

export interface DashboardData {
  medicine_count: number;
  prescription_count: number;
  /** 库存总值（整数分） */
  total_stock_value_cents: number;
  low_stock_count: number;
  low_stock_list: LowStockItem[];
  recent_prescriptions: Prescription[];
  /** 今日开方数（按本地日期匹配） */
  today_prescription_count: number;
  /** 今日销售收入（整数分，按本地日期匹配） */
  today_revenue_cents: number;
  /** 近 7 天每日营收与处方数趋势 */
  daily_trend: DashboardDailyTrend[];
  /** 今日应复诊（含逾期）患者列表，按应诊日期升序（最紧急在前） */
  follow_ups: FollowUpItem[];
}

export interface StatisticsSummary {
  prescription_count: number;
  /** 总金额（整数分） */
  total_amount_cents: number;
  medicine_kinds: number;
  /** 客单价（整数分） */
  avg_amount_cents: number;
}

export interface TopMedicine {
  medicine_name: string;
  total_quantity: number;
  /** 金额（整数分） */
  total_amount_cents: number;
}

export interface DailyTrend {
  date: string;
  prescription_count: number;
  /** 金额（整数分） */
  total_amount_cents: number;
}

export interface StatisticsData {
  summary: StatisticsSummary;
  top_medicines: TopMedicine[];
  daily_trend: DailyTrend[];
}

// ==================== 批量导入 / 导出 ====================

/** 批量导入药材记录（与 Rust MedicineImportRecord 对齐） */
export interface MedicineImportRecord {
  name: string;
  alias?: string;
  category?: string;
  nature?: string;
  taste?: string;
  meridian?: string;
  efficacy?: string;
  indications?: string;
  usage?: string;
  dosage?: string;
  contraindication?: string;
  notes?: string;
  /** 数值字段以字符串形式接收，Rust 端做 try_parse */
  quantity?: string;
  unit?: string;
  price?: string;
  min_stock?: string;
}

/** 批量导入结果 */
export interface BatchImportResult {
  inserted: number;
  updated: number;
  errors: string[];
}

// ==================== 自动更新 ====================

/** Gitee Release 解析后的更新信息 */
export interface UpdateInfo {
  version: string;
  release_name: string;
  changelog: string;
  download_url: string;
  file_size: number;
  /** 安装包 SHA256（十六进制小写），来自 Release 附带的 .sha256 文件；旧版 Release 为空串 */
  checksum: string;
}

/** 下载进度（由 Channel 推送） */
export interface DownloadProgress {
  downloaded: number;
  total: number;
}

/**
 * 启动时静默检查 + 下载的结果
 *
 * - `has_update=true` 且 `downloaded_path` 非空：已下载完成，前端弹窗引导用户立即安装
 * - `has_update=true` 且 `downloaded_path` 为空：发现新版本但下载失败或无 .exe 资源
 * - `has_update=false`：当前已是最新版本
 */
export interface SilentUpdateResult {
  has_update: boolean;
  info: UpdateInfo;
  /** 已下载到本地的安装包路径；空字符串表示未下载 */
  downloaded_path: string;
}

// ==================== 数据备份与恢复 ====================

/** 单次备份结果 */
export interface BackupInfo {
  backup_path: string;
  file_size: number;
  checksum: string;
  created_at: string;
  /** 备份文件是否经 Windows DPAPI 加密（旧备份缺省为 false） */
  encrypted?: boolean;
}

/** 备份列表项 */
export interface BackupEntry {
  backup_path: string;
  file_size: number;
  checksum: string;
  created_at: string;
  /** 备份文件是否经 Windows DPAPI 加密（旧备份缺省为 false） */
  encrypted?: boolean;
}

// ==================== 数据安全（应用锁） ====================
/** 应用锁状态 */
export interface SecurityStatus {
  /** 是否已启用（已设置 PIN） */
  enabled: boolean;
  /** 锁定保护剩余秒数（连续输错触发；0 表示未锁定） */
  locked_seconds: number;
  /** 当前连续输错次数 */
  failed_count: number;
}

/** PIN 校验结果：无论对错都以 resolve 返回，由 unlocked 区分 */
export interface LockVerifyResult {
  unlocked: boolean;
  message: string;
  /** 本次失败后剩余可尝试次数（锁定中为 0） */
  remaining_attempts: number;
  /** 锁定保护剩余秒数 */
  locked_seconds: number;
}

// ==================== 客户管理（患者档案） ====================

/** 患者档案（与 Rust Patient 对齐） */
export interface Patient {
  id: number | null;
  name: string;
  gender?: string;
  age?: number | null;
  phone?: string;
  address?: string;
  allergy?: string;
  medical_history?: string;
  notes?: string;
  created_at?: string;
  updated_at?: string;
}

/** 患者统计数据（与 Rust PatientStatistics 对齐） */
export interface PatientStatistics {
  prescription_count: number;
  /** 消费总额（整数分） */
  total_amount_cents: number;
  first_visit?: string | null;
  last_visit?: string | null;
}

/** 应用设置键值对（诊所抬头等） */
export interface AppSetting {
  key: string;
  value: string;
}

/** 我的方剂（医生个人习惯方），items 为模板明细数组 */
export interface MyTemplate {
  id: number | null;
  name: string;
  description: string;
  indication: string;
  /** 模板明细数组：[{name, quantity, unit}] */
  items: Array<{ name: string; quantity: number; unit: string }>;
}

/** 医师开方量统计（按开方人聚合） */
export interface DoctorStat {
  created_by: string;
  prescription_count: number;
  /** 金额（整数分） */
  total_amount_cents: number;
}

/** 旧版（perMachine 管理员安装）残留信息 */
export interface LegacyInstall {
  install_location: string;
  display_version: string;
  /** 当前运行的 exe 是否位于旧安装目录内（true = 尚未迁移到新版安装方式） */
  running_from_legacy: boolean;
}

/** 收款方式小计（日结用） */
export interface PaymentMethodSummary {
  method: string;
  count: number;
  /** 小计（整数分） */
  total_amount_cents: number;
}

/** 日结明细行（一笔收款） */
export interface SettlementItem {
  payment_id: number;
  prescription_id: number;
  patient_name: string;
  /** 收款金额（整数分） */
  amount_cents: number;
  method: string;
  paid_at?: string | null;
  operator: string;
}

/** 日结汇总（指定日期，localtime 口径） */
export interface DailySettlement {
  date: string;
  received_count: number;
  /** 已收合计（整数分） */
  received_total_cents: number;
  pending_count: number;
  /** 待收合计（整数分） */
  pending_total_cents: number;
  /** 当日作废的收款（按作废时间归日）：笔数与金额（冲正后仍归属其作废当日） */
  voided_count: number;
  /** 作废合计（整数分） */
  voided_total_cents: number;
  by_method: PaymentMethodSummary[];
  items: SettlementItem[];
}
