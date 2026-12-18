// 收款弹窗（v1.23.0 收敛：开方页保存后收款与历史页补收此前各养一份逐字节相同的实现）
//
// 组件拥有：金额输入（MoneyInput）+ 收款方式 + 收款人/备注 + 0 < 实收 ≤ 应收 的
// 前端拦截（0 元收款会让后端「待收」判定误以为已结清；超应收属录入错误）+
// recordPayment mutation + invalidatePaymentData 集中失效（收款影响处方状态、
// 患者消费统计、日结、看板与统计口径）+ 成功提示。调用方只传目标处方与 onClose。
import { useEffect, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { App, Button, Descriptions, Form, Input, Modal, Radio, Space } from 'antd';
import { recordPayment } from '@/api/tauri';
import { invalidatePaymentData } from '@/utils/cacheInvalidation';
import { formatError } from '@/utils/formatError';
import { formatCents } from '@/utils/money';
import MoneyInput from '@/components/MoneyInput';
import { PAYMENT_METHODS, paymentLabel } from '@/constants/payment';

/** 收款目标处方（调用方从行数据映射） */
export interface PaymentTarget {
  id: number;
  patientName: string;
  /** 应收金额（整数分；同一处方重复收款为修改金额，保留首次收款时间） */
  dueCents: number;
  /** 预填实收金额（分）——开方页保存后预填应收额 */
  prefillCents?: number | null;
  /** 预填收款人——开方页预填开方医生 */
  prefillOperator?: string;
}

interface PaymentModalProps {
  /** null = 关闭 */
  target: PaymentTarget | null;
  onClose: () => void;
  /** 取消按钮文案（开方页：暂不收款…；历史页缺省"取消"） */
  cancelText?: string;
  /** 是否显示患者/应收摘要（历史页显示；开方页上下文已明确，省略） */
  showSummary?: boolean;
}

export default function PaymentModal({
  target,
  onClose,
  cancelText = '取消',
  showSummary = false,
}: PaymentModalProps) {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const [amountCents, setAmountCents] = useState<number | null>(null);
  const [method, setMethod] = useState('cash');
  const [operator, setOperator] = useState('');
  const [notes, setNotes] = useState('');

  // 换目标（含关闭）时重置表单；开方页经 prefill* 预填应收额与开方医生
  useEffect(() => {
    setAmountCents(target?.prefillCents ?? null);
    setMethod('cash');
    setOperator(target?.prefillOperator ?? '');
    setNotes('');
  }, [target]);

  const payMutation = useMutation({
    mutationFn: (vars: { id: number; amountCents: number }) =>
      recordPayment(
        vars.id,
        vars.amountCents,
        method,
        operator.trim() || undefined,
        notes.trim() || undefined,
      ),
    onSuccess: (_id, vars) => {
      message.success(`已收款 ¥${formatCents(vars.amountCents)}（${paymentLabel(method)}）`);
      invalidatePaymentData(queryClient);
      onClose();
    },
    onError: (e: unknown) => message.error(formatError(e)),
  });

  const handleOk = () => {
    if (!target) return;
    // 0 元收款会让后端「待收」判定误以为已结清，且超过应收属录入错误，前端先拦
    if (amountCents === null || !Number.isFinite(amountCents) || amountCents <= 0) {
      message.error('收款金额必须大于 0');
      return;
    }
    if (amountCents > target.dueCents) {
      message.error(`实收金额不能超过应收金额 ¥${formatCents(target.dueCents)}`);
      return;
    }
    payMutation.mutate({ id: target.id, amountCents });
  };

  return (
    <Modal
      title={target ? `收款 · 处方 #${target.id}` : '收款'}
      open={target !== null}
      onCancel={onClose}
      footer={[
        <Button key="cancel" onClick={onClose}>
          {cancelText}
        </Button>,
        <Button key="ok" type="primary" loading={payMutation.isPending} onClick={handleOk}>
          确认收款 ¥{formatCents(amountCents ?? 0)}
        </Button>,
      ]}
      width={420}
    >
      {showSummary && target && (
        <Descriptions column={1} size="small" style={{ marginBottom: 12 }}>
          <Descriptions.Item label="患者">{target.patientName || '—'}</Descriptions.Item>
          <Descriptions.Item label="应收金额">¥{formatCents(target.dueCents)}</Descriptions.Item>
        </Descriptions>
      )}
      <Form layout="vertical">
        <Form.Item label="实收金额（元）" required style={{ marginBottom: 12 }}>
          <MoneyInput
            cents={amountCents}
            onChangeCents={setAmountCents}
            onPressEnter={handleOk}
          />
        </Form.Item>
        <Form.Item label="收款方式" style={{ marginBottom: 12 }}>
          <Radio.Group value={method} onChange={(e) => setMethod(e.target.value)}>
            {PAYMENT_METHODS.map((m) => (
              <Radio.Button key={m.value} value={m.value}>
                {m.label}
              </Radio.Button>
            ))}
          </Radio.Group>
        </Form.Item>
        <Space style={{ width: '100%' }} size={12} wrap>
          <Input
            placeholder="收款人（选填）"
            value={operator}
            maxLength={20}
            style={{ width: 160 }}
            onChange={(e) => setOperator(e.target.value)}
          />
          <Input
            placeholder="备注（选填，如抹零）"
            value={notes}
            maxLength={50}
            style={{ width: 200 }}
            onChange={(e) => setNotes(e.target.value)}
          />
        </Space>
      </Form>
    </Modal>
  );
}
