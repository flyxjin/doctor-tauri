// 缓存集中失效契约测试：锁定三个域函数必须覆盖的键前缀。
// 背景：['prescriptions'] 前缀匹配不到 ['patient-prescriptions'] 的坑历史上踩过两次，
// 失效逻辑集中到 cacheInvalidation.ts 后，这里防止未来改动再次漏键。
import { describe, expect, it } from 'vitest';
import type { QueryClient } from '@tanstack/react-query';
import {
  invalidatePaymentData,
  invalidatePrescriptionData,
  invalidateStockData,
} from '@/utils/cacheInvalidation';

/** 记录被失效的一级键前缀的 QueryClient 桩 */
function stubClient() {
  const invalidated: string[] = [];
  const client = {
    invalidateQueries: ({ queryKey }: { queryKey: unknown[] }) => {
      invalidated.push(String(queryKey[0]));
    },
  } as unknown as QueryClient;
  return { client, invalidated };
}

describe('缓存集中失效契约', () => {
  it('库存域：inventory / inventory-history / expiring-batches / dashboard 四键齐全', () => {
    const { client, invalidated } = stubClient();
    invalidateStockData(client);
    expect(new Set(invalidated)).toEqual(
      new Set(['inventory', 'inventory-history', 'expiring-batches', 'dashboard']),
    );
  });

  it('处方域：含患者视图派生键（patient-prescriptions / patient-recent / patient-statistics）', () => {
    const { client, invalidated } = stubClient();
    invalidatePrescriptionData(client);
    const keys = new Set(invalidated);
    // 核心契约：主键与"前缀匹配不到"的派生键必须同时出现
    for (const k of [
      'prescriptions',
      'patient-prescriptions',
      'patient-recent',
      'patient-statistics',
      'doctor-stats',
      'statistics',
      'dashboard',
      'inventory',
      'inventory-history',
      'expiring-batches',
    ]) {
      expect(keys.has(k), `处方域失效缺少 ${k}`).toBe(true);
    }
  });

  it('收款域：不改库存，但覆盖收款状态与钱相关视图', () => {
    const { client, invalidated } = stubClient();
    invalidatePaymentData(client);
    const keys = new Set(invalidated);
    for (const k of [
      'prescriptions',
      'patient-prescriptions',
      'patient-statistics',
      'daily-settlement',
      'statistics',
      'dashboard',
    ]) {
      expect(keys.has(k), `收款域失效缺少 ${k}`).toBe(true);
    }
    // 收款不影响库存与效期
    expect(keys.has('inventory')).toBe(false);
    expect(keys.has('expiring-batches')).toBe(false);
  });

  it('所有失效键均非空（防空字符串前缀导致全库失效）', () => {
    const { client, invalidated } = stubClient();
    invalidatePrescriptionData(client);
    invalidateStockData(client);
    invalidatePaymentData(client);
    expect(invalidated.length).toBeGreaterThan(0);
    for (const k of invalidated) {
      expect(k.length).toBeGreaterThan(0);
    }
  });
});
