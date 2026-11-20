// 收款日结单 HTML 生成与打印（v1.15.0）
//
// 复用处方打印的 iframe 方案（printHtmlInIframe），打印样式对齐处方笺：
// A4 纵向、诊所抬头、@media print。日结单是老板对账凭证，作废收款单独成节。

import { paymentLabel } from '@/constants/payment';
import { printHtmlInIframe } from '@/utils/print';
import { formatCents } from '@/utils/money';
import type { AppSetting, DailySettlement } from '@/types';

export interface ClinicHeader {
  name: string;
  address: string;
  phone: string;
}

/** 从 app_settings 提取打印抬头信息 */
export function clinicHeaderFromSettings(settings: AppSetting[] | undefined): ClinicHeader {
  const get = (k: string) => settings?.find((s) => s.key === k)?.value ?? '';
  return { name: get('clinic_name'), address: get('clinic_address'), phone: get('clinic_phone') };
}

/** HTML 转义（患者姓名/诊断/操作人为用户输入，防 XSS） */
function esc(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#x27;');
}

/** 金额入参为整数分 */
const money = (cents: number) => `¥${formatCents(cents)}`;

/** 构建日结单打印 HTML */
export function buildSettlementHtml(settlement: DailySettlement, clinic: ClinicHeader): string {
  const rows = settlement.items
    .map(
      (i, idx) => `<tr>
        <td class="c">${idx + 1}</td>
        <td class="c">#${i.prescription_id}</td>
        <td>${esc(i.patient_name || '—')}</td>
        <td class="r">${money(i.amount_cents)}</td>
        <td class="c">${esc(paymentLabel(i.method))}</td>
        <td class="c">${esc(i.operator || '—')}</td>
        <td class="c">${esc(i.paid_at || '—')}</td>
      </tr>`,
    )
    .join('');

  const methodRows = settlement.by_method
    .map(
      (m) =>
        `<tr><td>${esc(paymentLabel(m.method))}</td><td class="c">${m.count} 笔</td><td class="r">${money(
          m.total_amount_cents,
        )}</td></tr>`,
    )
    .join('');

  return `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8" />
<title>收款日结单 ${esc(settlement.date)}</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { font-family: -apple-system, 'PingFang SC', 'Microsoft YaHei UI', 'SimSun', sans-serif; color: #1a1a1a; padding: 32px 36px; }
  .head { text-align: center; margin-bottom: 20px; }
  .head h1 { font-size: 22px; letter-spacing: 2px; }
  .head .sub { font-size: 12px; color: #555; margin-top: 4px; }
  h2 { font-size: 14px; margin: 18px 0 8px; border-left: 4px solid #059669; padding-left: 8px; }
  table { width: 100%; border-collapse: collapse; font-size: 12px; }
  th, td { border: 1px solid #999; padding: 5px 8px; }
  th { background: #f2f4f7; font-weight: 600; }
  td.c { text-align: center; }
  td.r { text-align: right; }
  .summary { display: flex; gap: 24px; margin-bottom: 4px; }
  .summary .box { flex: 1; border: 1px solid #ddd; border-radius: 6px; padding: 10px 14px; }
  .summary .label { font-size: 12px; color: #555; }
  .summary .num { font-size: 18px; font-weight: 700; margin-top: 2px; }
  .num.green { color: #16A34A; }
  .num.orange { color: #D97706; }
  .num.red { color: #DC2626; }
  .void-note { font-size: 11px; color: #888; margin-top: 6px; }
  .foot { margin-top: 24px; font-size: 12px; color: #555; display: flex; justify-content: space-between; }
  @media print { body { padding: 0; } }
</style>
</head>
<body>
  <div class="head">
    <h1>${esc(clinic.name || '收款日结单')}</h1>
    <div class="sub">${esc([clinic.address, clinic.phone].filter(Boolean).join(' · '))}</div>
    <div class="sub">收款日结单 · ${esc(settlement.date)} · 打印时间 ${esc(
      new Date().toLocaleString('zh-CN', { hour12: false }),
    )}</div>
  </div>

  <div class="summary">
    <div class="box">
      <div class="label">已收（有效收款）</div>
      <div class="num green">${money(settlement.received_total_cents)} · ${settlement.received_count} 笔</div>
    </div>
    <div class="box">
      <div class="label">待收（未收 / 已作废待补收）</div>
      <div class="num orange">${money(settlement.pending_total_cents)} · ${settlement.pending_count} 笔</div>
    </div>
    <div class="box">
      <div class="label">当日作废</div>
      <div class="num red">${money(settlement.voided_total_cents)} · ${settlement.voided_count} 笔</div>
    </div>
  </div>
  ${
    settlement.voided_count > 0
      ? `<div class="void-note">当日存在 ${settlement.voided_count} 笔作废收款（合计 ${money(
          settlement.voided_total_cents,
        )}），作废金额不计入已收；作废原因可在应用内操作日志中追溯。</div>`
      : ''
  }

  <h2>收款方式小计</h2>
  <table>
    <thead><tr><th>方式</th><th style="width:120px">笔数</th><th style="width:140px">金额</th></tr></thead>
    <tbody>${methodRows || '<tr><td colspan="3" class="c">无</td></tr>'}</tbody>
  </table>

  <h2>收款明细（按收款时间归日）</h2>
  <table>
    <thead>
      <tr>
        <th style="width:36px">序号</th><th style="width:70px">处方号</th><th>患者</th>
        <th style="width:90px">金额</th><th style="width:80px">方式</th>
        <th style="width:90px">收款人</th><th style="width:150px">收款时间</th>
      </tr>
    </thead>
    <tbody>${rows || '<tr><td colspan="7" class="c">该日期暂无收款记录</td></tr>'}</tbody>
  </table>

  <div class="foot">
    <span>对账提示：已收金额应与收银实收一致，差异先核对"当日作废"。</span>
    <span>制单：____________&emsp;复核：____________</span>
  </div>
</body>
</html>`;
}

/** 生成并打印日结单（走系统打印对话框，可选择 Microsoft Print to PDF 存为 PDF） */
export async function printSettlement(settlement: DailySettlement, clinic: ClinicHeader): Promise<void> {
  await printHtmlInIframe(buildSettlementHtml(settlement, clinic));
}
