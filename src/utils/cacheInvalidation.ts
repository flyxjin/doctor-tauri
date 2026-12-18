// TanStack Query 缓存集中失效（v1.16.0 技术债清理；v1.21.0 键源切换到 queryKeys 工厂）
//
// 背景：各 mutation 手写失效清单已两次踩坑——`['prescriptions']` 前缀匹配不到
// `['patient-prescriptions', ...]`（见 History/Prescription 页注释），漏失效导致
// 页面展示旧缓存。现把"改了什么数据 → 哪些域要失效"收敛为按业务域的函数：
// 新增缓存键时先在 queryKeys.ts 落键，再决定归属哪个域函数，调用方无需再背清单。
//
// 域覆盖约定（键形状见 queryKeys.ts）：
// - prescriptions / patient-prescriptions / patient-recent   处方域
// - patient-statistics / doctor-stats                        统计派生域
// - inventory / inventory-history / expiring-batches         库存域
// - daily-settlement / dashboard / statistics                收款与报表域
// - medicines / patients                                     主数据域（当前无集中域函数，
//   经 useCrudMutations 的 queryKey 选项失效；批量导入见 BatchImport 页）

import type { QueryClient } from '@tanstack/react-query';
import { queryKeys } from '@/utils/queryKeys';

/** 库存变化（出入库 / 盘点 / 调价 / 开方扣减 / 删除回扣 / 批量导入）后需失效的全部域 */
export function invalidateStockData(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: queryKeys.inventory });
  qc.invalidateQueries({ queryKey: queryKeys.inventoryHistory.all });
  qc.invalidateQueries({ queryKey: queryKeys.expiringBatches.all });
  qc.invalidateQueries({ queryKey: queryKeys.dashboard });
}

/**
 * 处方结构变化（创建 / 删除）后需失效的全部域。
 *
 * 创建与删除都会改变库存（FEFO 扣减 / 批次回扣），因此包含库存域；
 * 患者详情抽屉、看板、统计、医师统计、复诊"最近处方"均派生自处方数据。
 */
export function invalidatePrescriptionData(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: queryKeys.prescriptions.all });
  qc.invalidateQueries({ queryKey: queryKeys.patientPrescriptions.all });
  qc.invalidateQueries({ queryKey: queryKeys.patientRecent.all });
  qc.invalidateQueries({ queryKey: queryKeys.patientStatistics.all });
  qc.invalidateQueries({ queryKey: queryKeys.doctorStats.all });
  // 删除处方会把对应收款记录改为 void（不再物理删除），日结金额/笔数随之变化；
  // 若不失效此键，30 秒缓存窗口内再次打开日结会看到旧金额（H1）
  qc.invalidateQueries({ queryKey: queryKeys.dailySettlement.all });
  qc.invalidateQueries({ queryKey: queryKeys.statistics.all });
  qc.invalidateQueries({ queryKey: queryKeys.dashboard });
  invalidateStockData(qc);
}

/**
 * 收款变化（收款 / 作废 / 冲正）后需失效的全部域。
 *
 * 收款不改库存与处方主体，只改收款状态与钱相关视图；
 * 日结与"今日营收"按收款口径派生。
 */
export function invalidatePaymentData(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: queryKeys.prescriptions.all });
  qc.invalidateQueries({ queryKey: queryKeys.patientPrescriptions.all });
  qc.invalidateQueries({ queryKey: queryKeys.patientStatistics.all });
  qc.invalidateQueries({ queryKey: queryKeys.dailySettlement.all });
  qc.invalidateQueries({ queryKey: queryKeys.statistics.all });
  qc.invalidateQueries({ queryKey: queryKeys.dashboard });
}

/** 药材主数据变化（批量导入 UPSERT 药材）后需失效的域 */
export function invalidateMedicineData(qc: QueryClient): void {
  qc.invalidateQueries({ queryKey: queryKeys.medicines.all });
}
