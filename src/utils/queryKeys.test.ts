// 查询键工厂 golden 测试：锁定工厂产物与历史内联字面量逐元素一致。
// 背景：v1.21.0 把 12 个文件 30 处内联 queryKey 收敛到 queryKeys.ts——
// 键形状就是缓存契约，任何形状变化都会导致缓存 miss 或旧键残留，这里钉死。
import { describe, expect, it } from 'vitest';
import { queryKeys } from '@/utils/queryKeys';

describe('查询键工厂 golden 形状', () => {
  it('药材 4 元键：缺省位保留 undefined（Prescription/MedicineList 共用缓存）', () => {
    expect(queryKeys.medicines.list()).toEqual(['medicines', undefined, undefined, undefined]);
    expect(queryKeys.medicines.list('甘草')).toEqual(['medicines', '甘草', undefined, undefined]);
    expect(queryKeys.medicines.list('甘草', '补虚药', '温')).toEqual([
      'medicines',
      '甘草',
      '补虚药',
      '温',
    ]);
  });

  it('null 与 undefined 归一为同一缓存槽（工厂只做 nullish 归一，空串保持原样）', () => {
    expect(queryKeys.inventoryHistory.list(null)).toEqual(queryKeys.inventoryHistory.list(undefined));
    // 空串是合法键片段（历史形态），工厂不吞掉
    expect(queryKeys.medicines.list('')).toEqual(['medicines', '', undefined, undefined]);
  });

  it('患者列表键：空串表示全量（历史形态，Prescription 全量 / Patients 过滤共用）', () => {
    expect(queryKeys.patients.list()).toEqual(['patients', '']);
    expect(queryKeys.patients.list('张三')).toEqual(['patients', '张三']);
  });

  it('处方列表键与域根构成前缀关系（失效按元素前缀匹配）', () => {
    const root = queryKeys.prescriptions.all;
    const detail = queryKeys.prescriptions.list('张三', '2026-11-01', '2026-11-30');
    expect(detail.slice(0, root.length)).toEqual(root);
    expect(detail).toEqual(['prescriptions', '张三', '2026-11-01', '2026-11-30']);
  });

  it('参数化键：日期/天数/药材/兼容性组合', () => {
    expect(queryKeys.dailySettlement.detail('2026-11-28')).toEqual(['daily-settlement', '2026-11-28']);
    expect(queryKeys.expiringBatches.list(30)).toEqual(['expiring-batches', 30]);
    expect(queryKeys.inventoryHistory.list(7)).toEqual(['inventory-history', 7]);
    expect(queryKeys.inventoryHistory.list(null)).toEqual(['inventory-history', undefined]);
    expect(queryKeys.patientPrescriptions.detail('李四')).toEqual(['patient-prescriptions', '李四']);
    expect(queryKeys.patientRecent.recent()).toEqual(['patient-recent', '']);
    expect(queryKeys.compatibility.check(['甘草', '甘遂'])).toEqual(['compatibility', '甘草|甘遂']);
    expect(queryKeys.operationLogs.list('CREATE', '2026-11-01', '2026-11-28')).toEqual([
      'operation-logs',
      'CREATE',
      '2026-11-01',
      '2026-11-28',
    ]);
    expect(queryKeys.statistics.range('2026-11-01', '2026-11-30')).toEqual([
      'statistics',
      '2026-11-01',
      '2026-11-30',
    ]);
    expect(queryKeys.doctorStats.range('2026-11-01', '2026-11-30')).toEqual([
      'doctor-stats',
      '2026-11-01',
      '2026-11-30',
    ]);
  });

  it('标量键：单一域根', () => {
    expect(queryKeys.dashboard).toEqual(['dashboard']);
    expect(queryKeys.inventory).toEqual(['inventory']);
    expect(queryKeys.appSettings).toEqual(['app-settings']);
    expect(queryKeys.securityStatus).toEqual(['security-status']);
    expect(queryKeys.backups).toEqual(['backups']);
    expect(queryKeys.myTemplates).toEqual(['my-templates']);
    expect(queryKeys.legacyInstall).toEqual(['legacy-install']);
    expect(queryKeys.freshInstall).toEqual(['fresh-install']);
  });

  it('每个带构造器的域根都是构造器产物的前缀（结构性防漏失效）', () => {
    // 抽查代表性域：根 + 任意参数产物必须满足前缀关系，
    // 否则 invalidateQueries(域根) 无法命中派生键
    const pairs: Array<[readonly unknown[], readonly unknown[]]> = [
      [queryKeys.medicines.all, queryKeys.medicines.list('a', 'b', 'c')],
      [queryKeys.patients.all, queryKeys.patients.list('张三')],
      [queryKeys.prescriptions.all, queryKeys.prescriptions.list('a')],
      [queryKeys.patientPrescriptions.all, queryKeys.patientPrescriptions.detail('a')],
      [queryKeys.patientStatistics.all, queryKeys.patientStatistics.detail('a')],
      [queryKeys.patientRecent.all, queryKeys.patientRecent.recent('a')],
      [queryKeys.inventoryHistory.all, queryKeys.inventoryHistory.list(1)],
      [queryKeys.expiringBatches.all, queryKeys.expiringBatches.list(30)],
      [queryKeys.dailySettlement.all, queryKeys.dailySettlement.detail('2026-01-01')],
      [queryKeys.statistics.all, queryKeys.statistics.range('a', 'b')],
      [queryKeys.doctorStats.all, queryKeys.doctorStats.range('a', 'b')],
      [queryKeys.operationLogs.all, queryKeys.operationLogs.list('x')],
      [queryKeys.compatibility.all, queryKeys.compatibility.check(['a'])],
    ];
    for (const [root, derived] of pairs) {
      expect(Array.isArray(root)).toBe(true);
      expect(derived.slice(0, root.length)).toEqual(root);
    }
  });
});
