// TanStack Query 查询键工厂（v1.21.0：全应用唯一键定义处）
//
// 背景：键形状曾散落在 12 个文件的 30 处内联字面量里，失效规则只活在
// cacheInvalidation 的注释里；['medicines', undefined, undefined, undefined] 与
// ['patients', keyword] 的元数靠各页手工对齐。现收敛为按域的键工厂：
// 页面 useQuery / fetchQuery 与 cacheInvalidation 的失效前缀都从这里取键——
// 键形状变更只改一处，新键不落工厂就没有失效规则的归属。
//
// 约定：
// - 每个域提供 `all`（域根）与具体查询构造器；TanStack 失效按数组逐元素
//   前缀匹配，因此构造器返回值必须是域根的延长（根可失效全部派生键）；
// - 可选参数在工厂内做 nullish 归一（null/undefined 等价同一缓存槽）；
//   空串是否归一由调用方决定（如 `keyword || undefined`），工厂保持原样传入
//   以逐字节保持历史键形状（golden 测试钉死）；
// - 改任何构造器的键形状都是**缓存契约破坏**：会使升级后首个请求全量 miss，
//   并可能让旧键残留在缓存里——必须同步检查 cacheInvalidation 的域覆盖。
export const queryKeys = {
  // ---------- 看板 ----------
  dashboard: ['dashboard'] as const,

  // ---------- 药材主数据（4 元键，缺省位必须保留：与 MedicineList 页共用缓存） ----------
  medicines: {
    all: ['medicines'] as const,
    list: (keyword?: string, category?: string, nature?: string) =>
      ['medicines', keyword ?? undefined, category ?? undefined, nature ?? undefined] as const,
  },

  // ---------- 患者 ----------
  patients: {
    all: ['patients'] as const,
    // 历史形态：空串表示全量列表（Prescription 页全量拉取 / Patients 页按关键字过滤共用缓存）
    list: (keyword?: string) => ['patients', keyword ?? ''] as const,
  },
  patientPrescriptions: {
    all: ['patient-prescriptions'] as const,
    // 抽屉未选中患者时键尾为 undefined（enabled 门控，不产生实际请求）
    detail: (name?: string) => ['patient-prescriptions', name ?? undefined] as const,
  },
  patientStatistics: {
    all: ['patient-statistics'] as const,
    detail: (name?: string) => ['patient-statistics', name ?? undefined] as const,
  },
  patientRecent: {
    all: ['patient-recent'] as const,
    recent: (name?: string) => ['patient-recent', name ?? ''] as const,
  },

  // ---------- 库存 ----------
  inventory: ['inventory'] as const,
  inventoryHistory: {
    all: ['inventory-history'] as const,
    list: (medicineId?: number | null) =>
      ['inventory-history', medicineId ?? undefined] as const,
  },
  expiringBatches: {
    all: ['expiring-batches'] as const,
    list: (warnDays?: number) => ['expiring-batches', warnDays ?? undefined] as const,
  },

  // ---------- 处方 ----------
  prescriptions: {
    all: ['prescriptions'] as const,
    list: (keyword?: string, startDate?: string, endDate?: string) =>
      ['prescriptions', keyword ?? undefined, startDate ?? undefined, endDate ?? undefined] as const,
  },

  // ---------- 收款与报表 ----------
  dailySettlement: {
    all: ['daily-settlement'] as const,
    detail: (date: string) => ['daily-settlement', date] as const,
  },
  statistics: {
    all: ['statistics'] as const,
    range: (startDate?: string, endDate?: string) =>
      ['statistics', startDate ?? undefined, endDate ?? undefined] as const,
  },
  doctorStats: {
    all: ['doctor-stats'] as const,
    range: (startDate?: string, endDate?: string) =>
      ['doctor-stats', startDate ?? undefined, endDate ?? undefined] as const,
  },

  // ---------- 应用与设置 ----------
  appSettings: ['app-settings'] as const,
  securityStatus: ['security-status'] as const,
  backups: ['backups'] as const,
  operationLogs: {
    all: ['operation-logs'] as const,
    list: (logType?: string, startDate?: string, endDate?: string) =>
      ['operation-logs', logType ?? undefined, startDate ?? undefined, endDate ?? undefined] as const,
  },
  myTemplates: ['my-templates'] as const,
  compatibility: {
    all: ['compatibility'] as const,
    check: (names: string[]) => ['compatibility', names.join('|')] as const,
  },
  legacyInstall: ['legacy-install'] as const,
  freshInstall: ['fresh-install'] as const,
} as const;
