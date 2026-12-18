import { useEffect, useMemo, useRef, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  App,
  AutoComplete,
  Button,
  Checkbox,
  DatePicker,
  Divider,
  Form,
  Input,
  InputNumber,
  Modal,
  Popconfirm,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { ColumnsType } from 'antd/es/table';
import { BookOutlined, DeleteOutlined, PrinterOutlined, SaveOutlined, WarningOutlined } from '@ant-design/icons';
import dayjs from 'dayjs';
import { pinyin } from 'pinyin-pro';
import {
  checkCompatibility,
  createPrescription,
  generatePrescriptionHtml,
  listInventory,
  listMedicines,
  listPatients,
  listPrescriptions,
  saveMyTemplate,
} from '@/api/tauri';
import EmptyState from '@/components/EmptyState';
import QueryErrorAlert from '@/components/QueryErrorAlert';
import TemplateSelector from '@/components/TemplateSelector';
import PaymentModal, { type PaymentTarget } from '@/components/PaymentModal';
import MoneyInput from '@/components/MoneyInput';
import { printHtmlInIframe } from '@/utils/print';
import { invalidatePrescriptionData } from '@/utils/cacheInvalidation';
import { formatError } from '@/utils/formatError';
import { aggregateInventory, expiryStatus } from '@/utils/inventory';
import { checkAllergy } from '@/utils/allergy';
import { parseDefaultDosage } from '@/utils/dosage';
import { setUnsavedChanges } from '@/utils/unsavedGuard';
import { formatCents } from '@/utils/money';
import { queryKeys } from '@/utils/queryKeys';
import type { Medicine, Patient, PrescriptionItem, PrescriptionWithItems } from '@/types';
import type { PrescriptionTemplate } from '@/services/templateService';
import { PRESCRIPTION_COPY_KEY } from '@/constants/prescription';

const { Title, Paragraph, Text } = Typography;

/** 帖数统一 clamp（提交校验、金额、库存预检、表格提示共用同一口径） */
const clampDosageCount = (value: unknown): number =>
  Math.min(999, Math.max(1, Math.round(Number(value) || 1)));

/** 表头字段是否有内容（用于未保存脏标记，含只改表头未加药材的场景） */
const hasText = (value: unknown): boolean =>
  value !== undefined && value !== null && String(value).trim() !== '';

interface PatientForm {
  patient_name: string;
  patient_age?: number;
  patient_gender: string;
  diagnosis: string;
  dosage_count: number;
  usage_method?: string;
  /** 复诊提醒天数（天；不选 = 不提醒） */
  follow_up_days?: number;
  created_by: string;
}

export default function PrescriptionPage() {
  const queryClient = useQueryClient();
  const { message, modal } = App.useApp();
  const [form] = Form.useForm<PatientForm>();

  // 表头字段监听集中在此：脏标记、金额与库存校验共用，避免页面下方重复 useWatch
  const patientNameWatch = Form.useWatch('patient_name', form);
  const patientAgeWatch = Form.useWatch('patient_age', form);
  const patientGenderWatch = Form.useWatch('patient_gender', form);
  const diagnosisWatch = Form.useWatch('diagnosis', form);
  const usageMethodWatch = Form.useWatch('usage_method', form);
  const followUpDaysWatch = Form.useWatch('follow_up_days', form);
  const createdByWatch = Form.useWatch('created_by', form);
  const rawDosageCount = Form.useWatch('dosage_count', form) ?? 1;
  const hasHeaderContent =
    hasText(patientNameWatch) ||
    hasText(patientAgeWatch) ||
    hasText(patientGenderWatch) ||
    hasText(diagnosisWatch) ||
    hasText(usageMethodWatch) ||
    hasText(createdByWatch) ||
    (followUpDaysWatch !== undefined && followUpDaysWatch !== null) ||
    rawDosageCount !== 1;

  const [keyword, setKeyword] = useState('');
  const [items, setItems] = useState<PrescriptionItem[]>([]);
  const [createdDate, setCreatedDate] = useState<dayjs.Dayjs>(dayjs());

  // 未保存脏标记：明细或任一表头字段有内容时都要拦截，避免只改表头切页被静默丢弃
  useEffect(() => {
    setUnsavedChanges(items.length > 0 || hasHeaderContent);
    return () => setUnsavedChanges(false);
  }, [items.length, hasHeaderContent]);
  const [lastCreatedId, setLastCreatedId] = useState<number | null>(null);
  const [printing, setPrinting] = useState(false);
  const [templateOpen, setTemplateOpen] = useState(false);
  const [forceConfirmOpen, setForceConfirmOpen] = useState(false);
  const [forceAcknowledged, setForceAcknowledged] = useState(false);
  // 当前选中患者的过敏史（用于开方时过敏预警）
  const [patientAllergy, setPatientAllergy] = useState<string | null>(null);

  // 患者档案列表（用于患者姓名 AutoComplete 与过敏史回填）
  const { data: patients, isError: patientsError, error: patientsErr, refetch: refetchPatients, isFetching: patientsFetching } = useQuery({
    queryKey: queryKeys.patients.list(),
    queryFn: () => listPatients(undefined),
    staleTime: 5 * 60 * 1000,
  });

  // 药材搜索：整库拉取 + 前端三路过滤（药材名/别名/拼音码），
  // 支持拼音首字母（如 dh→大黄/当归）与全拼检索；4 元 key 与 MedicineList 页共用缓存
  const { data: medicines, isError: medicinesError, error: medicinesErr, refetch: refetchMedicines, isFetching: medicinesFetching } = useQuery({
    queryKey: queryKeys.medicines.list(),
    queryFn: () => listMedicines(undefined, undefined),
    staleTime: 5 * 60 * 1000,
  });

  // 库存（用于取价格/单位与库存校验）
  const { data: inventory, isError: inventoryError, error: inventoryErr, refetch: refetchInventory, isFetching: inventoryFetching } = useQuery({
    queryKey: queryKeys.inventory,
    queryFn: listInventory,
    staleTime: 60 * 1000,
  });

  // 库存按药材聚合（一药多批后取总量与首批次价格/单位）
  const inventoryMap = useMemo(() => aggregateInventory(inventory ?? []), [inventory]);
  // FEFO 一致性：过期批次不可开方，库存提示只累加未过期批次（与后端 FEFO 排除过期批次一致）
  const usableInventoryMap = useMemo(
    () =>
      aggregateInventory(
        (inventory ?? []).filter((i) => expiryStatus(i.expiry_date) !== 'expired'),
      ),
    [inventory],
  );

  // 拼音码索引：药材名 → 全拼 / 首字母（如 甘草 → gancao / gc）
  const medicinePinyin = useMemo(() => {
    const map = new Map<number, { full: string; initials: string }>();
    for (const m of medicines ?? []) {
      if (m.id === null) continue;
      try {
        map.set(m.id, {
          full: pinyin(m.name, { toneType: 'none', type: 'array' }).join('').toLowerCase(),
          initials: pinyin(m.name, { pattern: 'first', toneType: 'none', type: 'array' })
            .join('')
            .toLowerCase(),
        });
      } catch {
        // 拼音转换失败不影响主流程（仍可按名称/别名匹配）
      }
    }
    return map;
  }, [medicines]);

  // 检索面板可见药材：名称/别名/分类/拼音码/拼音首字母 三路匹配
  const visibleMedicines = useMemo(() => {
    const kw = keyword.trim().toLowerCase();
    const list = medicines ?? [];
    if (!kw) return list;
    return list.filter((m) => {
      if (
        m.name.toLowerCase().includes(kw) ||
        (m.alias ?? '').toLowerCase().includes(kw) ||
        (m.category ?? '').toLowerCase().includes(kw)
      ) {
        return true;
      }
      if (m.id === null) return false;
      const py = medicinePinyin.get(m.id);
      return py ? py.full.includes(kw) || py.initials.includes(kw) : false;
    });
  }, [medicines, keyword, medicinePinyin]);

  // 患者姓名 AutoComplete 选项（显示姓名+年龄，选中后回填年龄/性别/过敏史）
  const patientOptions = useMemo(() => {
    return (patients ?? []).map((p) => ({
      value: p.name,
      label: (
        <div style={{ display: 'flex', justifyContent: 'space-between' }}>
          <span>{p.name}</span>
          <span style={{ color: 'var(--text-muted)', fontSize: 12 }}>
            {[p.gender, p.age != null ? `${p.age}岁` : ''].filter(Boolean).join(' · ')}
            {p.allergy ? ' · ⚠过敏' : ''}
          </span>
        </div>
      ),
      patient: p,
    }));
  }, [patients]);

  // 药材库 Map（用于过敏史校验时按 medicine_id 查 contraindication）
  const medicineMap = useMemo(() => {
    const map = new Map<number, Medicine>();
    for (const m of medicines ?? []) {
      if (m.id) map.set(m.id, m);
    }
    return map;
  }, [medicines]);

  // 过敏史冲突检测（患者有过敏史且处方非空时计算）
  const allergyConflicts = useMemo(() => {
    if (!patientAllergy || items.length === 0) return [];
    return checkAllergy(items, medicineMap, patientAllergy);
  }, [items, medicineMap, patientAllergy]);

  // 选中患者后回填年龄/性别/过敏史
  const handlePatientSelect = (value: string, option: { patient?: Patient }) => {
    const p = option.patient;
    if (!p) {
      setPatientAllergy(null);
      return;
    }
    form.setFieldsValue({
      patient_name: value,
      patient_age: p.age ?? undefined,
      patient_gender: p.gender ?? '',
    });
    setPatientAllergy(p.allergy ?? null);
  };

  // 处理复制的处方数据预填
  // - 表单头字段通过 form.setFieldsValue 预填，明细通过 setItems 预填
  // - 开方日期重置为当前时间（新处方）
  // - 重置 lastCreatedId，避免用户误打印上一张已保存处方
  const processCopyData = (raw: string) => {
    try {
      const payload = JSON.parse(raw) as {
        patient_name: string;
        patient_age?: number | null;
        patient_gender?: string;
        diagnosis?: string;
        created_by?: string;
        dosage_count?: number;
        usage_method?: string;
        follow_up_days?: number | null;
        items: Array<{
          medicine_id: number;
          medicine_name: string;
          quantity: number;
          unit: string;
          price_cents: number;
          amount_cents: number;
        }>;
      };
      form.setFieldsValue({
        patient_name: payload.patient_name,
        patient_age: payload.patient_age ?? undefined,
        patient_gender: payload.patient_gender ?? '',
        diagnosis: payload.diagnosis ?? '',
        created_by: payload.created_by ?? '',
        dosage_count: payload.dosage_count ?? 1,
        usage_method: payload.usage_method ?? '',
        follow_up_days: payload.follow_up_days ?? undefined,
      });
      setItems(
        payload.items.map((i) => ({
          medicine_id: i.medicine_id,
          medicine_name: i.medicine_name,
          quantity: i.quantity,
          unit: i.unit,
          price_cents: i.price_cents,
          amount_cents: Math.round(i.quantity * i.price_cents),
        })),
      );
      setCreatedDate(dayjs());
      setLastCreatedId(null);
      message.success(`已加载原方 ${payload.items.length} 味药材，请核对后保存`);
    } catch {
      message.error('复制的处方数据解析失败，请重试');
    }
  };

  // 挂载时检测 sessionStorage 是否有待复制的处方（来自 History 页「复制到处方」）
  //
  // 设计要点：
  // - 空依赖数组，仅在挂载时执行一次
  // - 读取后立即清除 key，避免刷新页面重复预填
  // - 沿用原方价格（医生可在处方页手动调整，符合复诊实际）
  // - 若当前已有未保存内容，弹窗确认是否覆盖，避免静默丢失用户工作
  useEffect(() => {
    const raw = sessionStorage.getItem(PRESCRIPTION_COPY_KEY);
    if (!raw) return;
    sessionStorage.removeItem(PRESCRIPTION_COPY_KEY);

    const hasUnsavedContent = items.length > 0 || form.getFieldValue('patient_name');
    if (hasUnsavedContent) {
      modal.confirm({
        title: '检测到待复制的处方',
        content: '当前已有未保存的处方内容，是否覆盖？',
        okText: '覆盖',
        cancelText: '取消',
        onOk: () => processCopyData(raw),
      });
    } else {
      processCopyData(raw);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 配伍禁忌检查（至少两味药才检查）
  const names = useMemo(() => items.map((i) => i.medicine_name), [items]);
  const { data: conflicts } = useQuery({
    queryKey: queryKeys.compatibility.check(names),
    queryFn: () => checkCompatibility(names),
    enabled: names.length >= 2,
  });
  // 处方内容或冲突集合变化后，之前的复核勾选作废，必须重新确认
  useEffect(() => {
    setForceAcknowledged(false);
    setForceConfirmOpen(false);
  }, [items, patientAllergy, conflicts, allergyConflicts]);

  const totalAmountCents = useMemo(
    () => items.reduce((sum, i) => sum + i.amount_cents, 0),
    [items],
  );
  // 帖数联动：合计金额、库存预检与表格库存提示均按 clamp 后的 单帖用量 × 帖数 计算
  const dosageCount = clampDosageCount(rawDosageCount);

  const createMutation = useMutation({
    mutationFn: createPrescription,
    onSuccess: (id, vars) => {
      message.success(`处方已保存（编号 ${id}）`);
      // 开方 = 处方结构变化 + FEFO 扣减库存，集中失效处方域与库存域
      // （原手写清单两次漏失效 patient-prescriptions，见 cacheInvalidation.ts 说明）
      invalidatePrescriptionData(queryClient);
      setLastCreatedId(id);
      // 保存成功后直接进入收款流程（可跳过，历史页可补收）；
      // 预填应收额与开方医生（原收款表单的 UX 保留）
      setPaymentModal({
        id,
        patientName: vars.patient_name,
        dueCents: vars.total_amount_cents,
        prefillCents: vars.total_amount_cents,
        prefillOperator: form.getFieldValue('created_by') ?? '',
      });
      // 重置
      form.resetFields();
      setItems([]);
      setCreatedDate(dayjs());
      setPatientAllergy(null);
    },
    onError: (e: unknown) => message.error(formatError(e)),
  });

  const handlePrint = async (id: number) => {
    setPrinting(true);
    try {
      const html = await generatePrescriptionHtml(id);
      printHtmlInIframe(html);
      message.success('已发送至打印预览');
    } catch (e) {
      message.error(formatError(e));
    } finally {
      setPrinting(false);
    }
  };

  const addMedicine = (m: Medicine) => {
    if (!m.id) return;
    const mid = m.id;
    if (items.some((i) => i.medicine_id === mid)) {
      message.warning(`${m.name} 已在处方中`);
      return;
    }
    const inv = inventoryMap.get(mid);
    const priceCents = inv?.priceCents ?? 0;
    const unit = inv?.unit ?? 'g';
    // 从药材 dosage 字段解析推荐起始用量（如"3-9g"取 3），无法解析时回退 10
    const quantity = parseDefaultDosage(m.dosage) ?? 10;
    setItems((prev) => [
      ...prev,
      {
        medicine_id: mid,
        medicine_name: m.name,
        quantity,
        unit,
        price_cents: priceCents,
        amount_cents: Math.round(quantity * priceCents),
      },
    ]);
  };

  // 应用方剂模板：自动填入诊断并按模板组成匹配药材加入处方
  const applyTemplate = async (template: PrescriptionTemplate) => {
    try {
      // 1. 自动设置诊断字段为模板主治
      form.setFieldValue('diagnosis', template.indication);

      const found: { medicine: Medicine; quantity: number }[] = [];
      const missing: string[] = [];

      // 2. 一次拉取全部药材，内存中按名称匹配（消除 N 次 invoke 调用）；
      //    fetchQuery 命中药材列表缓存（staleTime 5 分钟内不发请求）
      const allMedicines = await queryClient.fetchQuery({
        queryKey: queryKeys.medicines.list(),
        queryFn: () => listMedicines(undefined, undefined),
        staleTime: 5 * 60 * 1000,
      });
      const medicineByName = new Map(allMedicines.map((m) => [m.name, m]));
      for (const tpl of template.items) {
        const matched = medicineByName.get(tpl.name);
        if (matched && matched.id !== null) {
          found.push({ medicine: matched, quantity: tpl.quantity });
        } else {
          missing.push(tpl.name);
        }
      }

      // 3. 找到的药材添加到处方列表（跳过已存在，单价/单位取自库存）
      setItems((prev) => {
        const existingIds = new Set(prev.map((i) => i.medicine_id));
        const additions: PrescriptionItem[] = [];
        for (const { medicine, quantity } of found) {
          if (!medicine.id || existingIds.has(medicine.id)) continue;
          const mid = medicine.id;
          const inv = inventoryMap.get(mid);
          const priceCents = inv?.priceCents ?? 0;
          const unit = inv?.unit ?? 'g';
          additions.push({
            medicine_id: mid,
            medicine_name: medicine.name,
            quantity,
            unit,
            price_cents: priceCents,
            amount_cents: Math.round(quantity * priceCents),
          });
          existingIds.add(mid);
        }
        return [...prev, ...additions];
      });

      // 4. 未找到的药材提示
      if (missing.length > 0) {
        message.warning(`以下药材未找到：${missing.join('、')}`);
      }
      if (found.length > 0) {
        message.success(`已加载方剂「${template.name}」共 ${found.length} 味药材`);
      }
    } catch (e) {
      message.error(formatError(e));
    }
  };

  const updateItem = (index: number, field: 'quantity' | 'price_cents', value: number) => {
    setItems((prev) =>
      prev.map((it, i) => {
        if (i !== index) return it;
        const next = { ...it, [field]: value };
        next.amount_cents = Math.round(next.quantity * next.price_cents);
        return next;
      }),
    );
  };

  const removeItem = (index: number) => {
    setItems((prev) => prev.filter((_, i) => i !== index));
  };

  // 键盘选药：搜索框内 ↑/↓ 移动高亮、Enter 加入处方，鼠标悬停同步高亮。
  // 中文输入法组词状态的 Enter 是"确认拼音"而非选药，必须用 isComposing 拦截。
  const [activeIndex, setActiveIndex] = useState(0);
  const searchListRef = useRef<HTMLDivElement>(null);
  useEffect(() => setActiveIndex(0), [keyword]);
  useEffect(() => {
    searchListRef.current
      ?.querySelector('.medicine-search-item.active')
      ?.scrollIntoView({ block: 'nearest' });
  }, [activeIndex, visibleMedicines.length]);
  const onSearchKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActiveIndex((i) => Math.min(i + 1, Math.max(0, visibleMedicines.length - 1)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActiveIndex((i) => Math.max(i - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const m = visibleMedicines[activeIndex];
      if (m) addMedicine(m);
    }
  };

  // 姓名唯一匹配患者档案时建立外键关联（重名/无档案/手输未匹配保持 null，仍按姓名关联）
  const resolvePatientId = (name: string): number | null => {
    if (!name) return null;
    const matches = (patients ?? []).filter((p) => p.name === name);
    return matches.length === 1 ? matches[0].id ?? null : null;
  };

  // 复诊动线：患者姓名与档案唯一匹配时，取其最近 3 张处方供一键载入。
  // 重名患者提示：唯一匹配才建立档案外键关联，重名时静默降级为仅姓名关联——
  // 把这一降级显式提示给开方者，避免"以为关联了档案"的错觉（v1.15.0）
  const dupPatientCount = useMemo(() => {
    const n = String(patientNameWatch ?? '').trim();
    if (!n) return 0;
    return (patients ?? []).filter((p) => p.name === n).length;
  }, [patientNameWatch, patients]);
  // diagnosisWatch / usageMethodWatch 已在页面顶部集中监听（另存模板 description 用）
  const recentPrescriptions = useQuery({
    queryKey: queryKeys.patientRecent.recent(patientNameWatch),
    queryFn: async () => {
      const list = await listPrescriptions(
        patientNameWatch || undefined,
        undefined,
        undefined,
        20,
      );
      return list.filter((p) => p.patient_name === patientNameWatch).slice(0, 3);
    },
    enabled: !!patientNameWatch,
    staleTime: 30 * 1000,
  });

  // 一键载入历史处方（复诊复用）：表头 + 明细 + 帖数/煎服法一并带出
  const loadPrescriptionRecord = (record: PrescriptionWithItems) => {
    const apply = () => {
      form.setFieldsValue({
        patient_name: record.patient_name,
        patient_age: record.patient_age ?? undefined,
        patient_gender: record.patient_gender,
        diagnosis: record.diagnosis,
        created_by: record.created_by,
        dosage_count: record.dosage_count ?? 1,
        usage_method: record.usage_method ?? '',
        follow_up_days: record.follow_up_days ?? undefined,
      });
      setItems(record.items.map((i) => ({ ...i })));
      setCreatedDate(dayjs());
      setLastCreatedId(null);
      const matchedPatient = (patients ?? []).find((p) => p.name === record.patient_name);
      setPatientAllergy(matchedPatient?.allergy ?? null);
      message.success(`已载入处方 #${record.id}（${record.items.length} 味），请核对后保存`);
    };
    if (items.length > 0) {
      modal.confirm({
        title: '覆盖当前处方？',
        content: '载入历史处方将替换当前已录入的药材与表单内容',
        okText: '覆盖',
        cancelText: '取消',
        onOk: apply,
      });
    } else {
      apply();
    }
  };

  // 另存为我的方剂：把当前处方保存为个人模板（同名覆盖）
  const [saveTplOpen, setSaveTplOpen] = useState(false);
  const [saveTplName, setSaveTplName] = useState('');
  // 收款弹窗（保存成功后自动弹出；历史页可补收）。
  // 表单/校验/mutation/失效全部内聚在 PaymentModal 组件，页面只传目标处方
  const [paymentModal, setPaymentModal] = useState<PaymentTarget | null>(null);
  const saveTplMutation = useMutation({
    mutationFn: (vars: { name: string }) =>
      saveMyTemplate(
        vars.name,
        // description 存用法/煎服法，indication 存主治（诊断），与模板字段语义一致
        usageMethodWatch ?? '',
        diagnosisWatch ?? '',
        JSON.stringify(
          items.map((i) => ({ name: i.medicine_name, quantity: i.quantity, unit: i.unit })),
        ),
      ),
    onSuccess: (_id, vars) => {
      message.success(`已保存为我的方剂「${vars.name}」，可在方剂模板中调用`);
      queryClient.invalidateQueries({ queryKey: queryKeys.myTemplates });
      setSaveTplOpen(false);
    },
    onError: (e: unknown) => message.error(formatError(e)),
  });

  const handleOpenSaveTpl = () => {
    setSaveTplName((diagnosisWatch ?? '').slice(0, 20));
    setSaveTplOpen(true);
  };

  const handleSaveTplSubmit = () => {
    const name = saveTplName.trim();
    if (!name) {
      message.warning('请输入模板名称');
      return;
    }
    saveTplMutation.mutate({ name });
  };

  /** 真正落库：forceConfirm 仅在冲突已复核后为 true，无冲突时不带该字段 */
  const performSubmit = async (forceConfirm: boolean) => {
    // 防重入：快捷键/按钮连点时避免重复创建处方
    if (createMutation.isPending) return;
    try {
      const values = await form.validateFields();
      // 帖数统一 clamp：dosage_count 与 total_amount_cents 取同一个值，
      // 收款弹窗预填金额才与后端重算结果一致（M3）
      const finalDosage = clampDosageCount(values.dosage_count);
      createMutation.mutate({
        id: null,
        patient_id: resolvePatientId(values.patient_name ?? ''),
        patient_name: values.patient_name ?? '',
        patient_age: values.patient_age ?? null,
        patient_gender: values.patient_gender ?? '',
        diagnosis: values.diagnosis ?? '',
        dosage_count: finalDosage,
        usage_method: (values.usage_method ?? '').trim(),
        follow_up_days: values.follow_up_days ?? null,
        total_amount_cents: totalAmountCents * finalDosage,
        created_by: values.created_by ?? '',
        created_at: createdDate.format('YYYY-MM-DD HH:mm:ss'),
        items,
        // 无冲突时不带字段；有冲突且已勾选复核才传 true（后端强制确认契约）
        ...(forceConfirm ? { force_confirm: true } : {}),
      });
    } catch {
      // 表单校验失败
    }
  };

  const handleSubmit = async () => {
    // 防重入：快捷键/按钮连点时避免重复创建处方
    if (createMutation.isPending) return;
    if (items.length === 0) {
      message.warning('请至少添加一味药材');
      return;
    }
    // 确保库存数据已加载（复制处方后首次提交时可能尚未完成加载）
    // fetchQuery 必须显式传 queryFn（v5 不会继承 useQuery 的 queryFn，缺了直接抛 Missing queryFn）
    let invData = inventory;
    if (!invData) {
      try {
        message.loading({ content: '库存数据加载中...', key: 'inv-loading' });
        invData = await queryClient.fetchQuery({
          queryKey: queryKeys.inventory,
          queryFn: listInventory,
          staleTime: 60 * 1000,
        });
      } catch {
        message.error('库存数据加载失败，请稍后重试');
        return;
      } finally {
        message.destroy('inv-loading');
      }
    }
    // 库存预检只累加未过期批次：与后端 FEFO（排除过期批次）保持一致，
    // 避免"前端说够、后端扣减失败"
    const usableMap = aggregateInventory(
      (invData ?? []).filter((i) => expiryStatus(i.expiry_date) !== 'expired'),
    );
    const insufficient = items
      .map((i) => {
        const totalQty = usableMap.get(i.medicine_id)?.totalQty ?? 0;
        const demand = i.quantity * dosageCount;
        return totalQty < demand
          ? `${i.medicine_name}(需${demand}${i.unit}，可用${totalQty}${i.unit})`
          : null;
      })
      .filter((s): s is string => s !== null);
    if (insufficient.length > 0) {
      message.error(`库存不足：${insufficient.join('、')}`);
      return;
    }
    // 配伍禁忌/过敏冲突：必须弹出强制二次确认，勾选复核后才允许带 force_confirm 提交
    const hasConflicts = (conflicts?.length ?? 0) > 0 || allergyConflicts.length > 0;
    if (hasConflicts && !forceAcknowledged) {
      setForceConfirmOpen(true);
      return;
    }
    setForceConfirmOpen(false);
    await performSubmit(hasConflicts);
  };

  // Ctrl+S 保存处方：用 ref 始终指向最新 handleSubmit，
  // 监听器只注册一次，避免闭包陈旧与频繁重绑
  const handleSubmitRef = useRef(handleSubmit);
  handleSubmitRef.current = handleSubmit;
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && (e.key === 's' || e.key === 'S')) {
        e.preventDefault(); // 拦截浏览器/WebView 默认的「保存页面」行为
        // 模态框打开时不触发保存，避免误提交
        if (document.querySelector('.ant-modal-wrap:not([style*="display: none"])')) return;
        handleSubmitRef.current();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  const itemColumns: ColumnsType<PrescriptionItem> = [
    {
      title: '药材',
      dataIndex: 'medicine_name',
      key: 'medicine_name',
      width: 140,
      render: (name: string, r) => {
        // 与提交校验同口径：未过期批次可用量 vs 单帖用量 × 帖数
        const stock = usableInventoryMap.get(r.medicine_id);
        const totalQty = stock?.totalQty ?? 0;
        const demand = r.quantity * dosageCount;
        const insufficient = totalQty < demand;
        return (
          <div>
            <div>{name}</div>
            <div style={{ fontSize: 11, marginTop: 2 }}>
              {totalQty > 0 ? (
                // 使用 CSS 变量，深色主题下保持可读对比度
                <span style={{ color: insufficient ? 'var(--danger-color)' : 'var(--text-muted)' }}>
                  库存 {totalQty}{r.unit} / 需 {demand}{r.unit}
                  {insufficient && ' · 不足'}
                </span>
              ) : (
                <span style={{ color: 'var(--danger-color)' }}>无库存</span>
              )}
            </div>
          </div>
        );
      },
    },
    {
      title: '数量',
      dataIndex: 'quantity',
      key: 'quantity',
      width: 120,
      render: (q: number, _r, index) => (
        <InputNumber
          min={0.01}
          step={1}
          value={q}
          onChange={(v) => updateItem(index, 'quantity', Number(v ?? 0))}
        />
      ),
    },
    { title: '单位', dataIndex: 'unit', key: 'unit', width: 70 },
    {
      title: '单价',
      dataIndex: 'price_cents',
      key: 'price_cents',
      width: 110,
      render: (p: number, _r, index) => (
        <MoneyInput
          cents={p}
          onChangeCents={(c) => updateItem(index, 'price_cents', c ?? 0)}
          minYuan={0}
          addonAfter={null}
          width={110}
        />
      ),
    },
    {
      title: '金额',
      dataIndex: 'amount_cents',
      key: 'amount_cents',
      width: 100,
      align: 'right',
      render: (a: number) => `¥${formatCents(a)}`,
    },
    {
      title: '',
      key: 'action',
      width: 60,
      render: (_v, _r, index) => (
        <Button
          type="link"
          danger
          size="small"
          icon={<DeleteOutlined />}
          onClick={() => removeItem(index)}
        />
      ),
    },
  ];

  return (
    <div className="page-container prescription-page">
      <div className="page-header">
        <Title level={4} style={{ marginBottom: 4 }}>
          开处方
        </Title>
        <Paragraph type="secondary" style={{ margin: 0 }}>
          左侧检索药材加入处方，系统自动校验十八反/十九畏配伍禁忌并扣减库存
        </Paragraph>
      </div>

      {/* 辅助查询错误提示：患者档案/药材库/库存加载失败时展示，不阻塞开方流程 */}
      {patientsError && (
        <QueryErrorAlert
          error={patientsErr}
          onRetry={() => refetchPatients()}
          retrying={patientsFetching}
          message="加载患者档案失败（自动补全不可用，仍可手动输入）"
        />
      )}
      {medicinesError && (
        <QueryErrorAlert
          error={medicinesErr}
          onRetry={() => refetchMedicines()}
          retrying={medicinesFetching}
          message="加载药材列表失败（药材搜索不可用）"
        />
      )}
      {inventoryError && (
        <QueryErrorAlert
          error={inventoryErr}
          onRetry={() => refetchInventory()}
          retrying={inventoryFetching}
          message="加载库存数据失败（库存校验与价格回填不可用）"
        />
      )}

      {conflicts && conflicts.length > 0 && (
        <Alert
          className="compat-alert"
          type="error"
          showIcon
          message="配伍禁忌预警"
          description={
            <ul style={{ margin: 0, paddingLeft: 18 }}>
              {conflicts.map((c, i) => (
                <li key={i}>{c.description}</li>
              ))}
            </ul>
          }
        />
      )}

      {/* 患者过敏史提示与冲突预警 */}
      {patientAllergy && allergyConflicts.length === 0 && (
        <Alert
          type="warning"
          showIcon
          icon={<WarningOutlined />}
          style={{ marginBottom: 12 }}
          message={
            <span>
              患者过敏史：
              <Tag color="red" style={{ marginLeft: 4 }}>
                {patientAllergy}
              </Tag>
              <Text type="secondary" style={{ marginLeft: 8 }}>
                当前处方药材未命中过敏原
              </Text>
            </span>
          }
        />
      )}
      {allergyConflicts.length > 0 && (
        <Alert
          type="error"
          showIcon
          icon={<WarningOutlined />}
          style={{ marginBottom: 12 }}
          message="过敏史冲突预警"
          description={
            <ul style={{ margin: 0, paddingLeft: 18 }}>
              {allergyConflicts.map((c, i) => (
                <li key={i}>
                  处方含「{c.medicine_name}」— 患者对「{c.allergen}」过敏
                  {c.matchType === 'contraindication' && '（药材禁忌字段提及）'}
                </li>
              ))}
            </ul>
          }
        />
      )}

      <div className="prescription-layout">
        {/* 左侧：药材检索 */}
        <div className="prescription-search-panel">
          <Button
            icon={<BookOutlined />}
            block
            onClick={() => setTemplateOpen(true)}
            style={{ marginBottom: 8 }}
          >
            方剂模板
          </Button>
          <Input.Search
            placeholder="搜索药材（支持拼音首字母，如 dh）"
            allowClear
            onChange={(e) => setKeyword(e.target.value)}
            onKeyDown={onSearchKeyDown}
            style={{ marginBottom: 4 }}
          />
          <div style={{ fontSize: 11, color: 'var(--text-muted)', marginBottom: 6 }}>
            ↑↓ 选择 · Enter 加药
          </div>
          <div ref={searchListRef}>
            {visibleMedicines.length > 0 ? (
              visibleMedicines.map((m, idx) => (
                <div
                  key={m.id}
                  className={`medicine-search-item${idx === activeIndex ? ' active' : ''}`}
                  onMouseEnter={() => setActiveIndex(idx)}
                  onClick={() => addMedicine(m)}
                >
                  <div className="name">{m.name}</div>
                  <div className="meta">
                    {m.category ? `${m.category} · ` : ''}
                    {[m.nature, m.taste].filter(Boolean).join(' ') || '—'}
                  </div>
                </div>
              ))
            ) : (
              <EmptyState title="暂无药材，请搜索" />
            )}
          </div>
        </div>

        {/* 右侧：处方编辑 */}
        <div className="prescription-edit-panel">
          <Form form={form} layout="vertical" initialValues={{ dosage_count: 1 }}>
            <Space style={{ display: 'flex', width: '100%' }} size="middle" wrap>
              <Form.Item
                name="patient_name"
                label="患者姓名"
                rules={[{ required: true, message: '请输入患者姓名' }]}
                style={{ flex: 1, minWidth: 140 }}
                extra={
                  dupPatientCount > 1 ? (
                    <span style={{ color: 'var(--warning-color)' }}>
                      已有 {dupPatientCount} 位同名患者，本处方将不关联具体档案（仅按姓名记录）
                    </span>
                  ) : undefined
                }
              >
                <AutoComplete
                  placeholder="输入姓名可选择已有患者"
                  options={patientOptions}
                  filterOption={(input, option) =>
                    String(option?.value ?? '').toLowerCase().includes(input.toLowerCase())
                  }
                  onSelect={handlePatientSelect}
                  onChange={(v) => {
                    // 手动输入但未选中患者时，清除过敏史
                    const matched = patients?.find((p) => p.name === v);
                    setPatientAllergy(matched?.allergy ?? null);
                  }}
                />
              </Form.Item>
              <Form.Item name="patient_age" label="年龄" style={{ width: 100 }}>
                <InputNumber min={0} max={150} style={{ width: '100%' }} />
              </Form.Item>
              <Form.Item name="patient_gender" label="性别" style={{ width: 120 }}>
                <Select
                  placeholder="选择性别"
                  options={[
                    { label: '男', value: '男' },
                    { label: '女', value: '女' },
                  ]}
                />
              </Form.Item>
              <Form.Item
                name="dosage_count"
                label="帖数"
                rules={[{ required: true, message: '请输入帖数' }]}
                style={{ width: 90 }}
              >
                <InputNumber min={1} max={999} precision={0} style={{ width: '100%' }} />
              </Form.Item>
              <Form.Item name="follow_up_days" label="复诊提醒" style={{ width: 130 }}>
                <Select
                  allowClear
                  placeholder="不提醒"
                  options={[3, 7, 10, 14, 21, 30, 60, 90].map((v) => ({
                    value: v,
                    label: `${v} 天后`,
                  }))}
                />
              </Form.Item>
              <Form.Item
                name="usage_method"
                label="煎服法"
                style={{ flex: 1, minWidth: 240 }}
              >
                <AutoComplete
                  placeholder="如：水煎服，每日一剂，分早晚温服"
                  allowClear
                  options={[
                    { value: '水煎服，每日一剂，分早晚两次温服' },
                    { value: '水煎服，每日一剂，分三次温服' },
                    { value: '水煎服，两日一剂，分早晚温服' },
                    { value: '水煎服，每日一剂，代煎分袋' },
                    { value: '研末冲服，每次 3g，每日两次' },
                    { value: '外用，煎汤熏洗患处' },
                  ]}
                  filterOption={(input, option) =>
                    String(option?.value ?? '').toLowerCase().includes(input.toLowerCase())
                  }
                />
              </Form.Item>
              <Form.Item name="created_by" label="开方人" style={{ width: 140 }}>
                <Input placeholder="如：李医生" />
              </Form.Item>
              <Form.Item label="开方日期" style={{ width: 160 }}>
                <DatePicker
                  value={createdDate}
                  onChange={(v) => setCreatedDate(v ?? dayjs())}
                  format="YYYY-MM-DD"
                />
              </Form.Item>
            </Space>
            <Form.Item name="diagnosis" label="诊断">
              <Input.TextArea autoSize={{ minRows: 1 }} placeholder="诊断与证候" />
            </Form.Item>
          </Form>

          {/* 复诊动线：最近处方一键载入 */}
          {(recentPrescriptions.data?.length ?? 0) > 0 && (
            <div style={{ marginBottom: 8 }}>
              <Text type="secondary" style={{ fontSize: 12 }}>
                该患者最近处方（点击载入）：
              </Text>
              <div style={{ marginTop: 6 }}>
                <Space size={8} wrap>
                  {recentPrescriptions.data!.map((r) => (
                    <Button
                      key={r.id}
                      size="small"
                      onClick={() => loadPrescriptionRecord(r)}
                      title={r.usage_method || '水煎服'}
                    >
                      #{r.id} · {dayjs(r.created_at).format('MM-DD')} · {r.items.length}味 · ¥
                      {formatCents(r.total_amount_cents)}
                      {r.diagnosis ? ` · ${r.diagnosis.slice(0, 10)}` : ''}
                    </Button>
                  ))}
                </Space>
              </div>
            </div>
          )}

          <Divider style={{ margin: '8px 0 12px' }} />

          <Table<PrescriptionItem>
            rowKey={(r) => `${r.medicine_id}`}
            size="small"
            columns={itemColumns}
            dataSource={items}
            pagination={false}
            locale={{ emptyText: <EmptyState title="请添加药材到处方" /> }}
            footer={() => (
              <div style={{ textAlign: 'right', fontWeight: 600 }}>
                合计（单剂 ¥{formatCents(totalAmountCents)} × {dosageCount} 帖）：
                <Text type="danger">¥{formatCents(totalAmountCents * dosageCount)}</Text>
              </div>
            )}
          />

          <div style={{ marginTop: 16, textAlign: 'right' }}>
            <Space>
              <Popconfirm
                title="确认清空当前处方？"
                description="将清空所有药材与表单内容，此操作不可撤销"
                okText="清空"
                cancelText="取消"
                okButtonProps={{ danger: true }}
                onConfirm={() => {
                  form.resetFields();
                  setItems([]);
                  setCreatedDate(dayjs());
                  setLastCreatedId(null);
                  setPatientAllergy(null);
                }}
                disabled={items.length === 0 && !form.getFieldValue('patient_name')}
              >
                <Button
                  disabled={items.length === 0 && !form.getFieldValue('patient_name')}
                >
                  清空
                </Button>
              </Popconfirm>
              <Button
                icon={<SaveOutlined />}
                disabled={items.length === 0}
                onClick={handleOpenSaveTpl}
              >
                另存为我的方剂
              </Button>
              <Button
                type="primary"
                loading={createMutation.isPending}
                onClick={handleSubmit}
                title="快捷键：Ctrl+S"
              >
                保存处方（Ctrl+S）
              </Button>
              {lastCreatedId !== null && (
                <Button
                  icon={<PrinterOutlined />}
                  loading={printing}
                  onClick={() => handlePrint(lastCreatedId)}
                >
                  打印刚才的处方
                </Button>
              )}
            </Space>
          </div>
        </div>
      </div>

      {/* 配伍/过敏冲突强制二次确认：必须勾选复核后才允许带 force_confirm=true 保存 */}
      <Modal
        title="配伍禁忌 / 过敏冲突强制复核"
        open={forceConfirmOpen}
        onCancel={() => {
          setForceConfirmOpen(false);
          setForceAcknowledged(false);
        }}
        onOk={() => {
          setForceConfirmOpen(false);
          void performSubmit(true);
        }}
        okText="已复核，仍然保存"
        okButtonProps={{ disabled: !forceAcknowledged, danger: true }}
        cancelText="返回修改处方"
        width={560}
      >
        <Alert
          type="error"
          showIcon
          message="当前处方存在以下风险，继续保存将被记录为强制确认"
          description={
            <ul style={{ margin: 0, paddingLeft: 18 }}>
              {(conflicts ?? []).map((c, i) => (
                <li key={`compat-${i}`}>配伍禁忌：{c.description}</li>
              ))}
              {allergyConflicts.map((c, i) => (
                <li key={`allergy-${i}`}>
                  过敏冲突：{c.medicine_name} — 患者对「{c.allergen}」过敏
                </li>
              ))}
            </ul>
          }
        />
        <Checkbox
          checked={forceAcknowledged}
          onChange={(e) => setForceAcknowledged(e.target.checked)}
          style={{ marginTop: 12 }}
        >
          我已逐项复核以上配伍禁忌/过敏冲突，确认仍要保存此处方
        </Checkbox>
      </Modal>

      {/* 另存为我的方剂弹窗 */}
      <Modal
        title="另存为我的方剂"
        open={saveTplOpen}
        onCancel={() => setSaveTplOpen(false)}
        onOk={handleSaveTplSubmit}
        confirmLoading={saveTplMutation.isPending}
        okText="保存模板"
        cancelText="取消"
        width={420}
      >
        <Form layout="vertical">
          <Form.Item label="模板名称" required style={{ marginBottom: 8 }}>
            <Input
              value={saveTplName}
              maxLength={30}
              placeholder="如：小儿咳嗽经验方"
              onChange={(e) => setSaveTplName(e.target.value)}
            />
          </Form.Item>
        </Form>
        <Text type="secondary" style={{ fontSize: 12 }}>
          将把当前 {items.length} 味药材及剂量保存为个人模板
          {diagnosisWatch ? `（主治：${diagnosisWatch.slice(0, 30)}）` : ''}；
          同名模板会被覆盖，可在「方剂模板」中选择"我的方剂"分类查看。
        </Text>
      </Modal>

      {/* 收款弹窗（保存成功后自动弹出）：表单/校验/失效内聚在组件内 */}
      <PaymentModal
        target={paymentModal}
        onClose={() => setPaymentModal(null)}
        cancelText="暂不收款（可到处方历史补收）"
      />

      <TemplateSelector
        open={templateOpen}
        onClose={() => setTemplateOpen(false)}
        onSelect={applyTemplate}
      />
    </div>
  );
}
