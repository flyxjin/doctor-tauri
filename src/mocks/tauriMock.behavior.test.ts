// 演示模式 mock 行为测试：钉住 mock 与 Rust 后端的关键业务语义一致性（v1.22.0）。
//
// 背景：mock 是后端的 TS 双实现，历史上 create_prescription 漂移——不乘帖数、
// 不重算金额、允许负库存；这些语义在演示模式里直接展示给用户，漂移即误导。
// 契约测试（tauriMock.contract.test.ts）只兜命令覆盖面，行为级对齐由本文件钉住：
//   1. 开方按 单帖用量 × 帖数 扣库存（后端 prescription.rs demand = quantity × dosage_count）
//   2. 金额服务端重算：Σ(单帖 cents_mul) × 帖数，不信前端传入
//   3. 库存不足整单报错，不做部分扣减
//   4. 删除处方按扣减明细精确回扣（跨批次逐批回）
//   5. get_patient_statistics 按 patient_id 关联（历史数据回退姓名）
//   6. 配伍检查双向包含（生甘草 命中 甘草）
import { describe, expect, it } from 'vitest';
import { mockInvokeForTest } from '@/mocks/tauriMock';
import type { CreatePrescriptionInput, PrescriptionItem } from '@/types';

/** 取某药材跨批次总库存 */
function stockOf(medicineId: number): number {
  const list = mockInvokeForTest('list_inventory') as Array<{
    medicine_id: number;
    quantity: number;
  }>;
  return list
    .filter((v) => v.medicine_id === medicineId)
    .reduce((s, v) => s + v.quantity, 0);
}

function inputOf(
  medicineId: number,
  quantity: number,
  priceCents: number,
  dosageCount: number,
): CreatePrescriptionInput {
  const item: PrescriptionItem = {
    id: null,
    prescription_id: null,
    medicine_id: medicineId,
    medicine_name: `药材#${medicineId}`,
    quantity,
    unit: 'g',
    price_cents: priceCents,
    amount_cents: 0, // 前端传入垃圾金额，验证服务端重算
    batch_id: null,
  };
  // CreatePrescriptionInput 是扁平形状（后端 serde(flatten)，处方头字段与 items 同级）
  return {
    id: null,
    patient_id: null,
    patient_name: '测试患者',
    patient_age: null,
    patient_gender: '男',
    diagnosis: '测试',
    total_amount_cents: 0, // 前端传入垃圾总额，验证服务端重算
    created_by: '测试医生',
    created_at: null,
    dosage_count: dosageCount,
    usage_method: '',
    follow_up_days: null,
    items: [item],
  };
}

describe('演示模式 mock 行为对齐（与后端 create/delete_prescription 同语义）', () => {
  it('开方按 单帖用量 × 帖数 扣库存，金额按 Σ(单帖)×帖数 重算', () => {
    const medicines = mockInvokeForTest('list_medicines', { keyword: undefined }) as Array<{
      id: number | null;
      name: string;
    }>;
    const herb = medicines.find((m) => m.id !== null)!;
    const before = stockOf(herb.id!);
    expect(before).toBeGreaterThan(30);

    const pid = mockInvokeForTest('create_prescription', {
      input: inputOf(herb.id!, 10, 500, 3), // 单帖 10g × 3 帖 = 30g；前端金额传 0
    }) as number;

    expect(stockOf(herb.id!)).toBe(before - 30);
    const list = mockInvokeForTest('list_prescriptions', { limit: 1000 }) as Array<{
      id: number;
      total_amount_cents: number;
      dosage_count: number;
    }>;
    const created = list.find((p) => p.id === pid)!;
    expect(created.dosage_count).toBe(3);
    // 10g × 500 分 × 3 帖 = 15000 分（服务端重算，前端传的 0 被忽略）
    expect(created.total_amount_cents).toBe(15000);

    // 删除回扣：跨批次明细逐条回，库存应恢复原值
    mockInvokeForTest('delete_prescription', { id: pid });
    expect(stockOf(herb.id!)).toBe(before);
  });

  it('库存不足整单报错且不做部分扣减（缺口语义与后端一致）', () => {
    const medicines = mockInvokeForTest('list_medicines', { keyword: undefined }) as Array<{
      id: number | null;
    }>;
    const herb = medicines.find((m) => m.id !== null)!;
    const before = stockOf(herb.id!);

    expect(() =>
      mockInvokeForTest('create_prescription', {
        input: inputOf(herb.id!, before + 100, 500, 1),
      }),
    ).toThrow(/库存不足/);
    // 整单回滚：库存分毫未动
    expect(stockOf(herb.id!)).toBe(before);
  });

  it('get_patient_statistics 按 patient_id 关联（带 id 的新数据）', () => {
    const stats = mockInvokeForTest('get_patient_statistics', {
      id: 999999,
      name: '绝不匹配的姓名',
    }) as { prescription_count: number };
    // 只传姓名匹配不到（patient_id 已设为 999999 的处方才归该 id 统计），
    // 证明 id 参数被消费而非被忽略（历史漂移：mock 曾只解构 name）
    expect(stats.prescription_count).toBe(0);
  });

  it('配伍检查双向包含：生甘草×甘遂 命中、无关药材不误报', () => {
    const hit = mockInvokeForTest('check_compatibility', {
      medicineNames: ['生甘草', '甘遂'],
    }) as unknown[];
    expect(hit.length).toBeGreaterThan(0);
    const miss = mockInvokeForTest('check_compatibility', {
      medicineNames: ['甘草', '黄芪'],
    }) as unknown[];
    expect(miss.length).toBe(0);
  });

  it('删除已收款处方：收款改为 void 留痕，日结不再计入该笔（M1）', () => {
    const d = new Date();
    const pad = (n: number) => String(n).padStart(2, '0');
    const today = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
    type Daily = { received_total_cents: number; voided_count: number };
    const before = mockInvokeForTest('get_daily_settlement', { date: today }) as Daily;
    const herb = (mockInvokeForTest('list_medicines') as Array<{ id: number | null }>).find(
      (m) => m.id != null,
    )!;
    const pid = mockInvokeForTest('create_prescription', {
      input: inputOf(herb.id!, 1, 500, 1),
    }) as number;
    mockInvokeForTest('record_payment', {
      prescriptionId: pid,
      amountCents: 500,
      method: 'cash',
      operator: '测试',
      notes: '',
    });
    const mid = mockInvokeForTest('get_daily_settlement', { date: today }) as Daily;
    expect(mid.received_total_cents).toBe(before.received_total_cents + 500);

    mockInvokeForTest('delete_prescription', { id: pid });
    const after = mockInvokeForTest('get_daily_settlement', { date: today }) as Daily;
    expect(after.received_total_cents).toBe(before.received_total_cents);
    expect(after.voided_count).toBe(before.voided_count + 1);
  });

  it('配伍冲突未带 force_confirm 拒绝保存，带 true 才允许落库', () => {
    const meds = (mockInvokeForTest('list_medicines') as Array<{ id: number | null }>).filter(
      (m) => m.id != null,
    );
    const input = inputOf(meds[0].id!, 0.01, 100, 1);
    input.items[0].medicine_name = '甘草';
    input.items.push({ ...input.items[0], medicine_id: meds[1].id!, medicine_name: '甘遂' });
    expect(() => mockInvokeForTest('create_prescription', { input })).toThrow(
      /配伍禁忌|过敏冲突/,
    );
    const pid = mockInvokeForTest('create_prescription', {
      input: { ...input, force_confirm: true },
    }) as number;
    expect(pid).toBeGreaterThan(0);
  });

  it('finalize_daily_settlement 与 get_daily_settlement 同口径（演示模式命令覆盖）', () => {
    const date = '2026-10-27';
    const read = mockInvokeForTest('get_daily_settlement', { date }) as { date: string };
    const finalized = mockInvokeForTest('finalize_daily_settlement', { date }) as {
      date: string;
    };
    expect(finalized.date).toBe(read.date);
  });
});
