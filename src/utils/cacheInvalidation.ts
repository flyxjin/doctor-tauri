// TanStack Query 缓存集中失效（v1.16.0 技术债清理）
//
// 背景：各 mutation 手写失效清单已两次踩坑——`['prescriptions']` 前缀匹配不到
// `['patient-prescriptions', ...]`（见 History/Prescription 页注释），漏失效导致
// 页面展示旧缓存。现把"改了什么数据 → 哪些域要失效"收敛为按业务域的函数：
// 新增缓存键时改这里，调用方无需再背清单。
//
// 命名空间约定（与各页面 useQuery 的键保持一致，新增键必须落在某个前缀下）：
// - prescriptions / patient-prescriptions / patient-recent   处方域
// - patient-statistics / doctor-stats                        统计派生域
// - inventory / inventory-history / expiring-batches         库存域
// - daily-settlement / dashboard / statistics                收款与报表域
// - medicines / patients                                     主数据域

import type { QueryClient } from '@tanstack/react-query';

const K = {
  prescriptions: 'prescriptions',
  patientPrescriptions: 'patient-prescriptions',
  patientRecent: 'patient-recent',
  patientStatistics: 'patient-statistics',
  dailySettlement: 'daily-settlement',
  dashboard: 'dashboard',
  statistics: 'statistics',
  doctorStats: 'doctor-stats',
  inventory: 'inventory',
  inventoryHistory: 'inventory-history',
  expiringBatches: 'expiring-batches',
} as const;

/** 库存变化（出入库 / 盘点 / 调价 / 开方扣减 / 删除回扣）后需失效的全部域 */
export function invalidateStockData(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: [K.inventory] });
  qc.invalidateQueries({ queryKey: [K.inventoryHistory] });
  qc.invalidateQueries({ queryKey: [K.expiringBatches] });
  qc.invalidateQueries({ queryKey: [K.dashboard] });
}

/**
 * 处方结构变化（创建 / 删除）后需失效的全部域。
 *
 * 创建与删除都会改变库存（FEFO 扣减 / 批次回扣），因此包含库存域；
 * 患者详情抽屉、看板、统计、医师统计、复诊"最近处方"均派生自处方数据。
 */
export function invalidatePrescriptionData(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: [K.prescriptions] });
  qc.invalidateQueries({ queryKey: [K.patientPrescriptions] });
  qc.invalidateQueries({ queryKey: [K.patientRecent] });
  qc.invalidateQueries({ queryKey: [K.patientStatistics] });
  qc.invalidateQueries({ queryKey: [K.doctorStats] });
  qc.invalidateQueries({ queryKey: [K.statistics] });
  qc.invalidateQueries({ queryKey: [K.dashboard] });
  invalidateStockData(qc);
}

/**
 * 收款变化（收款 / 作废 / 冲正）后需失效的全部域。
 *
 * 收款不改库存与处方主体，只改收款状态与钱相关视图；
 * 日结与"今日营收"按收款口径派生。
 */
export function invalidatePaymentData(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: [K.prescriptions] });
  qc.invalidateQueries({ queryKey: [K.patientPrescriptions] });
  qc.invalidateQueries({ queryKey: [K.patientStatistics] });
  qc.invalidateQueries({ queryKey: [K.dailySettlement] });
  qc.invalidateQueries({ queryKey: [K.statistics] });
  qc.invalidateQueries({ queryKey: [K.dashboard] });
}
