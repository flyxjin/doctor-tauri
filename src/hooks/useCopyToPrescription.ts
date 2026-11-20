// 复制处方到处方页的通用 Hook
//
// 抽取自 History.tsx 与 Patients.tsx 中完全重复的 handleCopyToPrescription。
// 统一 payload 结构、sessionStorage 写入、跳转和消息提示。

import { useNavigate } from 'react-router-dom';
import { App } from 'antd';
import type { PrescriptionWithItems } from '@/types';
import { PRESCRIPTION_COPY_KEY } from '@/constants/prescription';

/**
 * 复制处方到处方页。
 *
 * 设计要点：
 * - 沿用原方价格（复诊常沿用原价，医生可在处方页手动调整）
 * - 不复制 created_at（新处方用当前时间）
 * - 不复制 id/prescription_id/batch_id（新处方为新行）
 *
 * @param onClose 可选的关闭回调（如关闭 Drawer/详情面板）
 */
export function useCopyToPrescription(onClose?: () => void) {
  const navigate = useNavigate();
  const { message } = App.useApp();

  const copyToPrescription = (record: PrescriptionWithItems) => {
    const payload = {
      patient_name: record.patient_name,
      patient_age: record.patient_age ?? null,
      patient_gender: record.patient_gender,
      diagnosis: record.diagnosis,
      created_by: record.created_by,
      dosage_count: record.dosage_count ?? 1,
      usage_method: record.usage_method ?? '',
      // 复诊提醒随方走：复诊动线（应诊列表/历史复制）正是设置提醒的场景，
      // 丢失会让看板"今日应复诊"在复诊后静默消失（v1.17.0 修复）
      follow_up_days: record.follow_up_days ?? null,
      items: record.items.map((i) => ({
        medicine_id: i.medicine_id,
        medicine_name: i.medicine_name,
        quantity: i.quantity,
        unit: i.unit,
        price_cents: i.price_cents,
        amount_cents: Math.round(i.quantity * i.price_cents),
      })),
    };
    sessionStorage.setItem(PRESCRIPTION_COPY_KEY, JSON.stringify(payload));
    onClose?.();
    navigate('/prescription');
    message.success(`已加载处方 #${record.id} 的 ${record.items.length} 味药材，请核对后保存`);
  };

  return { copyToPrescription };
}
