// @vitest-environment jsdom
// 收款弹窗组件测试（v1.23.0 组件化后首次可测）：
// 此前收款表单在 Prescription/History 两页各养一份且零页面级覆盖——
// 这是全应用风险最高的钱 UI。钉住：金额校验（>0 且 ≤应收）、预填、成功提交。
import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen, cleanup } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { App as AntdApp } from 'antd';
import PaymentModal, { type PaymentTarget } from '@/components/PaymentModal';
import * as api from '@/api/tauri';

vi.mock('@/api/tauri', () => ({
  recordPayment: vi.fn(),
}));

const target: PaymentTarget = {
  id: 7,
  patientName: '张三',
  dueCents: 5000, // 应收 50 元
};

function renderModal(overrides: Partial<PaymentTarget> = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <AntdApp>
        <PaymentModal target={{ ...target, ...overrides }} onClose={() => {}} />
      </AntdApp>
    </QueryClientProvider>,
  );
}

async function fillAmount(user: ReturnType<typeof userEvent.setup>, yuan: string) {
  const input = screen.getByRole('spinbutton');
  await user.clear(input);
  if (yuan !== '') await user.type(input, yuan);
}

beforeEach(() => {
  vi.mocked(api.recordPayment).mockReset();
  vi.mocked(api.recordPayment).mockResolvedValue(1);
});

afterEach(() => {
  cleanup();
});

describe('收款弹窗', () => {
  it('校验：金额 ≤ 0 或超过应收时拦截，不调用后端', async () => {
    const user = userEvent.setup();
    renderModal();

    // 空金额直接确认 → 拦截
    await user.click(screen.getByRole('button', { name: /确认收款/ }));
    expect(screen.getByText('收款金额必须大于 0')).toBeTruthy();
    expect(api.recordPayment).not.toHaveBeenCalled();

    // 超过应收（应收 50 元，输入 50.01）→ 拦截
    await fillAmount(user, '50.01');
    await user.click(screen.getByRole('button', { name: /确认收款/ }));
    expect(screen.getByText(/实收金额不能超过应收金额/)).toBeTruthy();
    expect(api.recordPayment).not.toHaveBeenCalled();
  });

  it('合法金额提交：以整数分调用 recordPayment，参数含方式/收款人/备注', async () => {
    const user = userEvent.setup();
    renderModal({ prefillCents: 4800, prefillOperator: '王药师' });

    // 预填应收/收款人（开方页保存后自动进入收款流程的 UX）
    expect(screen.getByRole('spinbutton')).toHaveValue('48.00');
    await user.type(screen.getByPlaceholderText('备注（选填，如抹零）'), '抹零');

    await user.click(screen.getByRole('button', { name: /确认收款/ }));
    await vi.waitFor(() => expect(api.recordPayment).toHaveBeenCalled());
    expect(api.recordPayment).toHaveBeenCalledWith(7, 4800, 'cash', '王药师', '抹零');
  });

  it('显示摘要（showSummary）与取消按钮文案可定制', () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <AntdApp>
          <PaymentModal
            target={target}
            onClose={() => {}}
            showSummary
            cancelText="暂不收款（可到处方历史补收）"
          />
        </AntdApp>
      </QueryClientProvider>,
    );
    expect(screen.getByText('张三')).toBeTruthy();
    expect(screen.getByText('¥50.00')).toBeTruthy();
    expect(screen.getByRole('button', { name: /暂不收款/ })).toBeTruthy();
  });
});
