import { useEffect, useMemo, useState } from 'react';
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useLocation, useNavigate } from 'react-router-dom';
import {
  Alert,
  App,
  Button,
  DatePicker,
  Descriptions,
  Drawer,
  Form,
  Grid,
  Input,
  InputNumber,
  Modal,
  Popconfirm,
  Radio,
  Space,
  Statistic,
  Table,
  Tag,
  Tooltip,
  Typography,
} from 'antd';
import type { ColumnsType } from 'antd/es/table';
import { CopyOutlined, DeleteOutlined, EyeOutlined, ExportOutlined, FilePdfOutlined, PrinterOutlined, StopOutlined, WalletOutlined } from '@ant-design/icons';
import dayjs, { type Dayjs } from 'dayjs';
import {
  deletePrescription,
  generatePrescriptionHtml,
  getAppSettings,
  getDailySettlement,
  listPrescriptions,
  recordPayment,
  voidPayment,
} from '@/api/tauri';
import { exportHtmlAsPdf, printHtmlInIframe } from '@/utils/print';
import { clinicHeaderFromSettings, printSettlement } from '@/utils/settlementPrint';
import { invalidatePaymentData, invalidatePrescriptionData } from '@/utils/cacheInvalidation';
import { useCopyToPrescription } from '@/hooks/useCopyToPrescription';
import { useCsvExport } from '@/hooks/useCsvExport';
import type { DailySettlement, PrescriptionItem, PrescriptionWithItems, SettlementItem } from '@/types';
import { PAYMENT_METHODS, paymentLabel } from '@/constants/payment';
import EmptyState from '@/components/EmptyState';
import QueryErrorAlert from '@/components/QueryErrorAlert';
import { formatError } from '@/utils/formatError';
import { formatCents } from '@/utils/money';
import { queryKeys } from '@/utils/queryKeys';

const { RangePicker } = DatePicker;
const { Title } = Typography;

/** 日期快捷预设 */
type QuickKey = 'today' | 'week' | 'month' | 'quarter';
const QUICK_PRESETS: { key: QuickKey; label: string }[] = [
  { key: 'today', label: '今天' },
  { key: 'week', label: '近 7 天' },
  { key: 'month', label: '本月' },
  { key: 'quarter', label: '近 3 月' },
];

/** 根据预设 key 计算日期范围 */
function getPresetRange(key: QuickKey): [Dayjs, Dayjs] {
  const today = dayjs();
  switch (key) {
    case 'today':
      return [today.startOf('day'), today];
    case 'week':
      return [today.subtract(6, 'day').startOf('day'), today];
    case 'month':
      return [today.startOf('month'), today];
    case 'quarter':
      return [today.subtract(2, 'month').startOf('month'), today];
  }
}

export default function HistoryPage() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const { message } = App.useApp();
  const [keyword, setKeyword] = useState('');
  const [dateRange, setDateRange] = useState<[Dayjs, Dayjs] | null>(null);
  // 当前选中的日期预设；null 表示未选或用户自定义了日期范围
  const [quickKey, setQuickKey] = useState<QuickKey | null>(null);
  const [detail, setDetail] = useState<PrescriptionWithItems | null>(null);
  const [printingId, setPrintingId] = useState<number | null>(null);

  // 收款：历史页补收 + 开方后弹窗复用同一表单状态
  const [payTarget, setPayTarget] = useState<PrescriptionWithItems | null>(null);
  const [payAmountCents, setPayAmountCents] = useState<number | null>(null);
  const [payMethod, setPayMethod] = useState('cash');
  const [payOperator, setPayOperator] = useState('');
  const [payNotes, setPayNotes] = useState('');
  const payMutation = useMutation({
    mutationFn: (vars: { id: number; amountCents: number }) =>
      recordPayment(vars.id, vars.amountCents, payMethod, payOperator.trim() || undefined, payNotes.trim() || undefined),
    onSuccess: (_id, vars) => {
      message.success(`已收款 ¥${formatCents(vars.amountCents)}（${paymentLabel(payMethod)}）`);
      invalidatePaymentRelated();
      setPayTarget(null);
    },
    onError: (e: unknown) => message.error(formatError(e)),
  });

  // 作废收款（账务冲正）：保留记录标记作废，处方回到待收，可重新收款
  const [voidTarget, setVoidTarget] = useState<PrescriptionWithItems | null>(null);
  const [voidReason, setVoidReason] = useState('');
  const [voidOperator, setVoidOperator] = useState('');
  const voidMutation = useMutation({
    mutationFn: (vars: { id: number; reason: string; operator?: string }) =>
      voidPayment(vars.id, vars.reason, vars.operator),
    onSuccess: () => {
      message.success('收款已作废，处方回到待收；如需修正金额请重新收款');
      invalidatePaymentRelated();
      setVoidTarget(null);
      setVoidReason('');
    },
    onError: (e: unknown) => message.error(formatError(e)),
  });

  // 收款/作废统一走集中失效：收款影响处方状态、患者统计、日结、看板与统计口径
  const invalidatePaymentRelated = () => invalidatePaymentData(queryClient);

  // 打印抬头（诊所信息）：与处方打印共用 ['app-settings'] 缓存
  const { data: appSettings } = useQuery({
    queryKey: queryKeys.appSettings,
    queryFn: getAppSettings,
    staleTime: 5 * 60 * 1000,
  });
  const [printingSettlement, setPrintingSettlement] = useState(false);
  const handlePrintSettlement = async () => {
    if (!settlement) return;
    setPrintingSettlement(true);
    try {
      await printSettlement(settlement, clinicHeaderFromSettings(appSettings));
      message.success('已发送至打印预览（可另存为 PDF）');
    } catch (e) {
      message.error(formatError(e));
    } finally {
      setPrintingSettlement(false);
    }
  };

  // 收款日结：按日期汇总收款方式小计与明细
  const [settleOpen, setSettleOpen] = useState(false);
  const [settleDate, setSettleDate] = useState<Dayjs>(dayjs());
  const { data: settlement, isFetching: settleFetching } = useQuery<DailySettlement>({
    queryKey: queryKeys.dailySettlement.detail(settleDate.format('YYYY-MM-DD')),
    queryFn: () => getDailySettlement(settleDate.format('YYYY-MM-DD')),
    enabled: settleOpen,
  });
  const [exportingPdfId, setExportingPdfId] = useState<number | null>(null);

  // CSV 导出：复用统一 hook（统一保存机制、时间戳格式、提示文案）
  const { exportCsv } = useCsvExport({ filenamePrefix: '处方历史', label: '处方记录' });

  // 后端日期筛选：将日期范围传入 SQL 查询，避免拉取全量再前端过滤
  const startDate = dateRange?.[0]?.format('YYYY-MM-DD');
  const endDate = dateRange?.[1]?.format('YYYY-MM-DD');

  const { data, isLoading, isError, error, refetch, isFetching } = useQuery({
    queryKey: queryKeys.prescriptions.list(keyword, startDate, endDate),
    queryFn: () => listPrescriptions(keyword || undefined, startDate, endDate, 500),
    // 处方历史变更频率中等，缓存 1 分钟；新建/删除后由 mutation 失效
    staleTime: 60 * 1000,
    // 关键字/日期筛选切换时保留上一次结果，避免表格闪烁；仅搜索列表场景使用
    placeholderData: keepPreviousData,
  });

  // 从 Dashboard 跳转而来时，自动定位并打开对应处方详情
  const focusId = (location.state as { focusId?: number } | null)?.focusId;
  useEffect(() => {
    if (!focusId || !data || detail) return;
    const target = data.find((p) => p.id === focusId);
    if (target) {
      setDetail(target);
      // 消费后清除 location.state，避免返回时重复触发
      navigate(location.pathname, { replace: true, state: null });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusId, data]);

  // 汇总统计
  const summary = useMemo(() => {
    const list = data ?? [];
    const totalAmountCents = list.reduce((s, p) => s + p.total_amount_cents, 0);
    const totalItems = list.reduce((s, p) => s + p.items.length, 0);
    return { count: list.length, totalAmountCents, totalItems };
  }, [data]);

  const deleteMutation = useMutation({
    mutationFn: deletePrescription,
    onSuccess: () => {
      message.success('处方已删除（库存已回扣）');
      // 删除处方 = 处方结构变化 + 批次回扣库存，集中失效处方域与库存域
      invalidatePrescriptionData(queryClient);
      setDetail(null);
    },
    onError: (e: unknown) => message.error(formatError(e)),
  });

  // 导出当前筛选结果为 CSV（统一走 saveTextToDownloads，与其它页面行为一致）
  const handleExportCsv = () => {
    const list = data ?? [];
    const rows: (string | number | null | undefined)[][] = [
      ['处方号', '患者姓名', '性别', '年龄', '诊断', '味数', '金额', '开方人', '开方时间'],
    ];
    for (const p of list) {
      rows.push([
        p.id ?? '',
        p.patient_name,
        p.patient_gender,
        p.patient_age ?? '',
        p.diagnosis,
        p.items.length,
        formatCents(p.total_amount_cents),
        p.created_by,
        p.created_at ?? '',
      ]);
    }
    void exportCsv(rows, list.length);
  };

  const handlePrint = async (id: number) => {
    setPrintingId(id);
    try {
      const html = await generatePrescriptionHtml(id);
      await printHtmlInIframe(html);
      message.success('已发送至打印预览');
    } catch (e) {
      message.error(formatError(e));
    } finally {
      setPrintingId(null);
    }
  };

  /**
   * 导出处方为 PDF 文件
   *
   * 调用后端 generate_prescription_html 生成处方 HTML，
   * 再通过 iframe + window.print() 触发系统打印对话框。
   * 用户在对话框中选择「Microsoft Print to PDF」作为打印机即可保存为 PDF。
   */
  const handleExportPdf = async (id: number) => {
    setExportingPdfId(id);
    try {
      const html = await generatePrescriptionHtml(id);
      message.info('请在打印对话框中选择「Microsoft Print to PDF」作为打印机，然后点击保存');
      await exportHtmlAsPdf(html);
      message.success('已打开打印对话框，选择 PDF 打印机即可导出');
    } catch (e) {
      message.error(formatError(e));
    } finally {
      setExportingPdfId(null);
    }
  };

  /** 复制到处方：复用通用 hook，关闭详情 Drawer 后跳转 */
  const { copyToPrescription } = useCopyToPrescription(() => setDetail(null));
  const handleCopyToPrescription = (record: PrescriptionWithItems) => {
    copyToPrescription(record);
  };

  // 响应式列：按视口断点分级显示（高分屏缩放后 CSS 视口显著变窄）
  const screens = Grid.useBreakpoint();
  const showLg = !!screens.lg; // ≥992：+ 性别/年龄
  const showXl = !!screens.xl; // ≥1200：+ 处方号/时间
  const showXxl = !!screens.xxl; // ≥1600：+ 开方人

  const columns: ColumnsType<PrescriptionWithItems> = [
    ...(showXl
      ? [{
          title: '处方号',
          dataIndex: 'id',
          key: 'id',
          width: 80,
          fixed: 'left' as const,
        }]
      : []),
    { title: '患者', dataIndex: 'patient_name', key: 'patient_name', width: 100 },
    ...(showLg
      ? [
          {
            title: '性别',
            dataIndex: 'patient_gender',
            key: 'patient_gender',
            width: 70,
          },
          { title: '年龄', dataIndex: 'patient_age', key: 'patient_age', width: 70 },
        ]
      : []),
    {
      title: '诊断',
      dataIndex: 'diagnosis',
      key: 'diagnosis',
      ellipsis: true,
    },
    {
      title: '味数',
      key: 'item_count',
      width: 80,
      align: 'center' as const,
      render: (_v: unknown, r: PrescriptionWithItems) => r.items.length,
    },
    {
      title: '金额',
      dataIndex: 'total_amount_cents',
      key: 'total_amount_cents',
      width: 110,
      align: 'right' as const,
      render: (v: number) => (
        <Tag color="blue" style={{ borderRadius: 4 }}>
          ¥{formatCents(v)}
        </Tag>
      ),
    },
    {
      title: '收款',
      key: 'payment',
      width: 90,
      render: (_v: unknown, r: PrescriptionWithItems) => {
        if (r.payment_id && r.payment_status === 'void') {
          return (
            <Tooltip title="收款已作废，处方回到待收；可重新收款冲正">
              <Tag color="red" style={{ borderRadius: 4 }}>
                已作废
              </Tag>
            </Tooltip>
          );
        }
        if (r.payment_id) {
          return (
            <Tag color="green" style={{ borderRadius: 4 }}>
              {paymentLabel(r.payment_method)}
            </Tag>
          );
        }
        return (
          <Tag color="orange" style={{ borderRadius: 4 }}>
            未收
          </Tag>
        );
      },
    },
    ...(showXxl
      ? [{ title: '开方人', dataIndex: 'created_by', key: 'created_by', width: 90 }]
      : []),
    ...(showXl
      ? [{
          title: '时间',
          dataIndex: 'created_at',
          key: 'created_at',
          width: 180,
        }]
      : []),
    {
      title: '操作',
      key: 'action',
      width: 190,
      fixed: 'right',
      render: (_v, record) => (
        <Space size={2}>
          <Tooltip title="详情">
            <Button
              type="text"
              size="small"
              icon={<EyeOutlined />}
              onClick={() => setDetail(record)}
            />
          </Tooltip>
          {(!record.payment_id || record.payment_status === 'void') && (
            <Tooltip title={record.payment_status === 'void' ? '重新收款（冲正）' : '收款'}>
              <Button
                type="text"
                size="small"
                icon={<WalletOutlined />}
                onClick={() => {
                  setPayTarget(record);
                  setPayAmountCents(record.total_amount_cents);
                  setPayMethod('cash');
                  setPayOperator('');
                  setPayNotes('');
                }}
              />
            </Tooltip>
          )}
          {record.payment_id && record.payment_status === 'ok' && (
            <Tooltip title="作废收款（账务冲正，需填原因）">
              <Button
                type="text"
                size="small"
                danger
                icon={<StopOutlined />}
                onClick={() => {
                  setVoidTarget(record);
                  setVoidReason('');
                  setVoidOperator('');
                }}
              />
            </Tooltip>
          )}
          <Tooltip title="复制到处方">
            <Button
              type="text"
              size="small"
              icon={<CopyOutlined />}
              onClick={() => handleCopyToPrescription(record)}
            />
          </Tooltip>
          <Tooltip title="打印">
            <Button
              type="text"
              size="small"
              icon={<PrinterOutlined />}
              loading={printingId === record.id}
              onClick={() => handlePrint(record.id!)}
            />
          </Tooltip>
          <Tooltip title="导出 PDF">
            <Button
              type="text"
              size="small"
              icon={<FilePdfOutlined />}
              loading={exportingPdfId === record.id}
              onClick={() => handleExportPdf(record.id!)}
            />
          </Tooltip>
          <Popconfirm
            title="确认删除该处方？"
            description={
              record.payment_id
                ? `该处方已收款 ¥${formatCents(record.total_amount_cents)}，删除将同时作废收款记录（请线下退款）并回扣库存，不可撤销`
                : '将回扣库存，此操作不可撤销'
            }
            onConfirm={() => deleteMutation.mutate(record.id!)}
            okText="删除"
            cancelText="取消"
            okButtonProps={{ danger: true }}
          >
            <Tooltip title="删除">
              <Button type="text" size="small" danger icon={<DeleteOutlined />} />
            </Tooltip>
          </Popconfirm>
        </Space>
      ),
    },
  ];

  const itemColumns: ColumnsType<PrescriptionItem> = [
    { title: '药材', dataIndex: 'medicine_name', key: 'medicine_name' },
    { title: '数量', dataIndex: 'quantity', key: 'quantity', width: 100 },
    { title: '单位', dataIndex: 'unit', key: 'unit', width: 80 },
    {
      title: '单价',
      dataIndex: 'price_cents',
      key: 'price_cents',
      width: 100,
      align: 'right',
      render: (p: number) => `¥${formatCents(p)}`,
    },
    {
      title: '金额',
      dataIndex: 'amount_cents',
      key: 'amount_cents',
      width: 110,
      align: 'right',
      render: (a: number) => `¥${formatCents(a)}`,
    },
  ];

  return (
    <div className="page-container">
      <div className="page-header">
        <h1 className="page-title">处方历史</h1>
        <p className="page-subtitle">查询历史处方、查看明细、导出报表</p>
      </div>

      {/* 汇总统计（卡片化，与页面整体风格一致） */}
      <div className="quick-actions" style={{ display: 'flex', gap: 48 }}>
        <Statistic title="处方数" value={summary.count} loading={isLoading} />
        <Statistic title="总味数" value={summary.totalItems} loading={isLoading} />
        <Statistic
          title="总金额"
          value={summary.totalAmountCents / 100}
          precision={2}
          prefix="¥"
          loading={isLoading}
          valueStyle={{ color: 'var(--danger-color)' }}
        />
      </div>

      {/* 单次查询上限提示：汇总与导出仅覆盖当前返回的 500 条 */}
      {data && data.length >= 500 && (
        <Alert
          type="warning"
          showIcon
          style={{ marginBottom: 16 }}
          message="结果较多，仅显示最近 500 条处方"
          description="上方汇总与 CSV 导出仅覆盖当前返回的记录。如需查看更早的处方，请使用搜索关键字或日期范围缩小查询范围。"
        />
      )}

      <div className="table-card">
        {isError && (
          <QueryErrorAlert
            error={error}
            onRetry={() => refetch()}
            retrying={isFetching}
            message="加载处方历史失败"
          />
        )}
        <Space style={{ marginBottom: 16, width: '100%', justifyContent: 'space-between' }} wrap>
          <Space>
            <Input.Search
              placeholder="按患者姓名或诊断搜索"
              allowClear
              style={{ width: 260 }}
              onSearch={setKeyword}
            />
            <Space.Compact>
              {QUICK_PRESETS.map((p) => (
                <Button
                  key={p.key}
                  type={quickKey === p.key ? 'primary' : 'default'}
                  onClick={() => {
                    setDateRange(getPresetRange(p.key));
                    setQuickKey(p.key);
                  }}
                >
                  {p.label}
                </Button>
              ))}
            </Space.Compact>
            <RangePicker
              value={dateRange as [Dayjs, Dayjs] | null}
              onChange={(dates) => {
                if (dates && dates[0] && dates[1]) {
                  setDateRange([dates[0], dates[1]]);
                  // 手动选择日期后取消预设高亮
                  setQuickKey(null);
                } else {
                  setDateRange(null);
                  setQuickKey(null);
                }
              }}
              placeholder={['开始日期', '结束日期']}
            />
            {dateRange && (
              <Button
                size="small"
                onClick={() => {
                  setDateRange(null);
                  setQuickKey(null);
                }}
              >
                清除日期
              </Button>
            )}
          </Space>
          <Space>
            <Button icon={<WalletOutlined />} onClick={() => setSettleOpen(true)}>
              收款日结
            </Button>
            <Button
              icon={<ExportOutlined />}
              onClick={handleExportCsv}
              disabled={!data || data.length === 0}
            >
              导出 CSV
            </Button>
          </Space>
        </Space>
        <Table<PrescriptionWithItems>
          rowKey="id"
          loading={isLoading}
          columns={columns}
          dataSource={data}
          scroll={{ x: showXxl ? 950 : showXl ? 810 : 590 }}
          pagination={{ pageSize: 15, showSizeChanger: true }}
          onRow={(record) => ({
            // 双击行快速打开详情，与列表页交互一致
            onDoubleClick: () => setDetail(record),
            style: { cursor: 'pointer' },
          })}
          locale={{
            emptyText: (
              <EmptyState
                title={keyword || dateRange ? '未找到匹配处方' : '暂无处方记录'}
                description={
                  keyword || dateRange
                    ? '尝试更换搜索关键字或日期范围'
                    : '系统开方后历史记录将显示在此处'
                }
              />
            ),
          }}
        />
      </div>

      <Drawer
        title={`处方详情 #${detail?.id ?? ''}`}
        open={!!detail}
        onClose={() => setDetail(null)}
        width={640}
        extra={
          detail && (
            <Space size="small">
              <Button
                size="small"
                icon={<CopyOutlined />}
                onClick={() => handleCopyToPrescription(detail)}
              >
                复制到处方
              </Button>
              <Button
                size="small"
                icon={<PrinterOutlined />}
                loading={printingId === detail.id}
                onClick={() => handlePrint(detail.id!)}
              >
                打印
              </Button>
              <Button
                size="small"
                icon={<FilePdfOutlined />}
                loading={exportingPdfId === detail.id}
                onClick={() => handleExportPdf(detail.id!)}
              >
                导出PDF
              </Button>
              <Popconfirm
                title="确认删除该处方？"
                description="将回扣库存，此操作不可撤销"
                onConfirm={() => deleteMutation.mutate(detail.id!)}
                okText="删除"
                cancelText="取消"
                okButtonProps={{ danger: true }}
              >
                <Button danger size="small">
                  删除处方
                </Button>
              </Popconfirm>
            </Space>
          )
        }
      >
        {detail && (
          <>
            <Descriptions column={2} size="small" bordered>
              <Descriptions.Item label="患者姓名" span={1}>
                {detail.patient_name}
              </Descriptions.Item>
              <Descriptions.Item label="性别" span={1}>
                {detail.patient_gender || '-'}
              </Descriptions.Item>
              <Descriptions.Item label="年龄" span={1}>
                {detail.patient_age ?? '-'}
              </Descriptions.Item>
              <Descriptions.Item label="开方人" span={1}>
                {detail.created_by || '-'}
              </Descriptions.Item>
              <Descriptions.Item label="总金额" span={1}>
                <Tag color="blue" style={{ borderRadius: 4 }}>
                  ¥{formatCents(detail.total_amount_cents)}
                </Tag>
              </Descriptions.Item>
              <Descriptions.Item label="诊断" span={2}>
                {detail.diagnosis || '-'}
              </Descriptions.Item>
              <Descriptions.Item label="开方时间" span={2}>
                {detail.created_at || '-'}
              </Descriptions.Item>
            </Descriptions>
            <Title level={5} style={{ marginTop: 16 }}>
              处方明细
            </Title>
            <Table<PrescriptionItem>
              rowKey={(r) => `${r.medicine_id}`}
              size="small"
              columns={itemColumns}
              dataSource={detail.items}
              pagination={false}
              locale={{
                emptyText: <EmptyState title="无明细" description="该处方未录入药材明细" />,
              }}
              summary={(rows) => (
                <Table.Summary.Row>
                  <Table.Summary.Cell index={0}>合计</Table.Summary.Cell>
                  <Table.Summary.Cell index={1} />
                  <Table.Summary.Cell index={2} />
                  <Table.Summary.Cell index={3} />
                  <Table.Summary.Cell index={4} align="right">
                    ¥{formatCents(rows.reduce((s, r) => s + r.amount_cents, 0))}
                  </Table.Summary.Cell>
                </Table.Summary.Row>
              )}
            />
          </>
        )}
      </Drawer>

      {/* 收款弹窗（历史页补收） */}
      <Modal
        title={`收款 · 处方 #${payTarget?.id ?? ''}`}
        open={payTarget !== null}
        onCancel={() => setPayTarget(null)}
        footer={[
          <Button key="cancel" onClick={() => setPayTarget(null)}>
            取消
          </Button>,
          <Button
            key="ok"
            type="primary"
            loading={payMutation.isPending}
            onClick={() => {
              const due = payTarget?.total_amount_cents ?? 0;
              // 0 元收款会让后端「待收」判定误以为已结清，且超过应收属录入错误，前端先拦
              if (payAmountCents === null || !Number.isFinite(payAmountCents) || payAmountCents <= 0) {
                message.error('收款金额必须大于 0');
                return;
              }
              if (payAmountCents > due) {
                message.error(`实收金额不能超过应收金额 ¥${formatCents(due)}`);
                return;
              }
              payMutation.mutate({ id: payTarget!.id!, amountCents: payAmountCents });
            }}
          >
            确认收款 ¥{formatCents(payAmountCents ?? 0)}
          </Button>,
        ]}
        width={420}
      >
        <Descriptions column={1} size="small" style={{ marginBottom: 12 }}>
          <Descriptions.Item label="患者">{payTarget?.patient_name || '—'}</Descriptions.Item>
          <Descriptions.Item label="应收金额">
            ¥{formatCents(payTarget?.total_amount_cents ?? 0)}
          </Descriptions.Item>
        </Descriptions>
        <Form layout="vertical">
          <Form.Item label="实收金额（元）" required style={{ marginBottom: 12 }}>
            <InputNumber
              min={0.01}
              max={1_000_000}
              step={0.01}
              precision={2}
              value={payAmountCents == null ? null : payAmountCents / 100}
              onChange={(v) => setPayAmountCents(v == null ? null : Math.round(Number(v) * 100))}
              style={{ width: '100%' }}
              addonAfter="元"
            />
          </Form.Item>
          <Form.Item label="收款方式" style={{ marginBottom: 12 }}>
            <Radio.Group value={payMethod} onChange={(e) => setPayMethod(e.target.value)}>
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
              value={payOperator}
              maxLength={20}
              style={{ width: 160 }}
              onChange={(e) => setPayOperator(e.target.value)}
            />
            <Input
              placeholder="备注（选填，如抹零）"
              value={payNotes}
              maxLength={50}
              style={{ width: 200 }}
              onChange={(e) => setPayNotes(e.target.value)}
            />
          </Space>
        </Form>
      </Modal>

      {/* 作废收款弹窗（账务冲正，原因必填留痕） */}
      <Modal
        title={`作废收款 · 处方 #${voidTarget?.id ?? ''}`}
        open={voidTarget !== null}
        onCancel={() => setVoidTarget(null)}
        okText="确认作废"
        cancelText="取消"
        okButtonProps={{ danger: true, disabled: !voidReason.trim() }}
        confirmLoading={voidMutation.isPending}
        onOk={() => voidMutation.mutate({ id: voidTarget!.id!, reason: voidReason.trim(), operator: voidOperator.trim() || undefined })}
        width={440}
      >
        <Space direction="vertical" style={{ width: '100%' }} size={12}>
          <Alert
            type="warning"
            showIcon
            message={`将作废 ${voidTarget?.patient_name || '该患者'} 的收款 ¥${formatCents(voidTarget?.total_amount_cents ?? 0)}`}
            description="作废后处方回到「待收」，可重新收款修正金额；作废记录保留用于对账，作废原因必填。线下退款请自行与患者结清。"
          />
          <Input
            placeholder="作废原因（必填，如：金额录错 / 患者退费）"
            value={voidReason}
            maxLength={50}
            onChange={(e) => setVoidReason(e.target.value)}
          />
          <Input
            placeholder="操作人（选填）"
            value={voidOperator}
            maxLength={20}
            onChange={(e) => setVoidOperator(e.target.value)}
          />
        </Space>
      </Modal>

      {/* 收款日结弹窗 */}
      <Modal
        title="收款日结"
        open={settleOpen}
        onCancel={() => setSettleOpen(false)}
        footer={null}
        width={680}
      >
        <Space style={{ marginBottom: 16 }} wrap>
          <DatePicker
            value={settleDate}
            onChange={(v) => v && setSettleDate(v)}
            allowClear={false}
          />
          <Button
            icon={<PrinterOutlined />}
            loading={printingSettlement}
            disabled={!settlement}
            onClick={() => void handlePrintSettlement()}
          >
            打印日结单
          </Button>
          {settlement && (
            <>
              <Tag color="green">已收 {settlement.received_count} 笔 · ¥{formatCents(settlement.received_total_cents)}</Tag>
              {settlement.pending_count > 0 && (
                <Tag color="orange">待收 {settlement.pending_count} 笔 · ¥{formatCents(settlement.pending_total_cents)}</Tag>
              )}
              {settlement.voided_count > 0 && (
                <Tag color="red">作废 {settlement.voided_count} 笔 · ¥{formatCents(settlement.voided_total_cents)}</Tag>
              )}
              {settlement.by_method.map((m) => (
                <Tag key={m.method} color="blue">
                  {paymentLabel(m.method)} {m.count} 笔 · ¥{formatCents(m.total_amount_cents)}
                </Tag>
              ))}
            </>
          )}
        </Space>
        <Table<SettlementItem>
          rowKey="payment_id"
          size="small"
          loading={settleFetching}
          dataSource={settlement?.items ?? []}
          pagination={false}
          locale={{ emptyText: <EmptyState title="该日期暂无收款记录" /> }}
          columns={[
            { title: '处方号', dataIndex: 'prescription_id', key: 'prescription_id', width: 80 },
            { title: '患者', dataIndex: 'patient_name', key: 'patient_name' },
            { title: '金额', dataIndex: 'amount_cents', key: 'amount_cents', width: 90, align: 'right' as const, render: (v: number) => `¥${formatCents(v)}` },
            { title: '方式', dataIndex: 'method', key: 'method', width: 70, render: (m: string) => paymentLabel(m) },
            { title: '收款人', dataIndex: 'operator', key: 'operator', width: 90 },
            { title: '时间', dataIndex: 'paid_at', key: 'paid_at', width: 160 },
          ]}
        />
      </Modal>
    </div>
  );
}
