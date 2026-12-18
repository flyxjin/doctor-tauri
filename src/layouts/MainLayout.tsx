import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  App,
  Button,
  Input,
  InputNumber,
  Layout,
  Menu,
  Modal,
  Space,
  Steps,
  Table,
  Tag,
  Typography,
  Spin,
} from 'antd';
import {
  DashboardOutlined,
  MedicineBoxOutlined,
  FileTextOutlined,
  TeamOutlined,
  DatabaseOutlined,
  HistoryOutlined,
  BarChartOutlined,
  ImportOutlined,
  SettingOutlined,
  MenuFoldOutlined,
  MenuUnfoldOutlined,
  BulbOutlined,
  BulbFilled,
  QuestionCircleOutlined,
} from '@ant-design/icons';
import type { MenuProps } from 'antd';
import { Outlet, useLocation, useNavigate } from 'react-router-dom';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import {
  checkAndDownloadSilently,
  detectLegacyInstall,
  getAppSettings,
  installUpdate,
  isFreshInstall,
  listBackups,
  openUninstallPanel,
  setAppSetting,
  setupSecurityLock,
} from '@/api/tauri';
import { formatFileSize } from '@/utils/format';
import { formatError } from '@/utils/formatError';
import { showRecoveryCodeModal } from '@/utils/lockRecovery';
import { hasUnsavedChanges } from '@/utils/unsavedGuard';
import { queryKeys } from '@/utils/queryKeys';
import { APP_VERSION } from '@/constants/version';
import { useThemeMode } from '@/theme/ThemeContext';
import type { LegacyInstall } from '@/types';

const { Header, Sider, Content } = Layout;
const { Paragraph, Text } = Typography;

type NavItem = { key: string; icon: React.ReactNode; label: string };

/** 侧边栏导航项（扁平定义，用于选中态匹配与标题回显） */
const NAV_ITEMS: NavItem[] = [
  { key: '/', icon: <DashboardOutlined />, label: '首页概览' },
  { key: '/medicines', icon: <MedicineBoxOutlined />, label: '药材管理' },
  { key: '/prescription', icon: <FileTextOutlined />, label: '开处方' },
  { key: '/patients', icon: <TeamOutlined />, label: '客户管理' },
  { key: '/inventory', icon: <DatabaseOutlined />, label: '库存管理' },
  { key: '/history', icon: <HistoryOutlined />, label: '处方历史' },
  { key: '/statistics', icon: <BarChartOutlined />, label: '销售统计' },
  { key: '/batch-import', icon: <ImportOutlined />, label: '批量导入' },
  { key: '/settings', icon: <SettingOutlined />, label: '系统设置' },
];

/** 格式化当前日期 */
function formatToday(): string {
  const now = new Date();
  const weekdays = ['日', '一', '二', '三', '四', '五', '六'];
  return `${now.getFullYear()}年${now.getMonth() + 1}月${now.getDate()}日 星期${weekdays[now.getDay()]}`;
}

/** 菜单分组定义：首页独立 + 业务组 + 数据组 + 系统设置独立 */
const MENU_GROUPS = [
  {
    key: 'grp-business',
    label: '业务',
    children: ['/prescription', '/patients', '/history'],
  },
  {
    key: 'grp-data',
    label: '数据',
    children: ['/medicines', '/inventory', '/statistics', '/batch-import'],
  },
] as const;

/** 快捷键帮助清单（F1 弹窗展示） */
const SHORTCUT_LIST = [
  { key: 'Ctrl + 1 ~ 9', desc: '快速切换页面（按菜单顺序）' },
  { key: 'Ctrl + S', desc: '保存处方（开处方页）' },
  { key: 'F1', desc: '打开/关闭本快捷键帮助' },
];

export default function MainLayout() {
  const location = useLocation();
  const navigate = useNavigate();
  const { message, modal } = App.useApp();
  const queryClient = useQueryClient();
  const { mode: themeMode, toggle: toggleTheme } = useThemeMode();
  const [installing, setInstalling] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const [helpOpen, setHelpOpen] = useState(false);
  // 默认展开所有分组，便于用户发现功能
  const [openKeys, setOpenKeys] = useState<string[]>(['grp-business', 'grp-data']);
  // 内容区滚动容器：页面高度变化与切页滚动复位都发生在这里，窗口/侧栏不滚动
  const contentRef = useRef<HTMLElement>(null);

  // 旧版（管理员安装）残留检测：用于更新弹窗的迁移提示与一次性清理引导
  const { data: legacyInstall } = useQuery({
    queryKey: queryKeys.legacyInstall,
    queryFn: detectLegacyInstall,
    staleTime: 60 * 1000,
  });
  const legacyInstallRef = useRef<LegacyInstall | null>(null);
  legacyInstallRef.current = legacyInstall ?? null;

  // 全局设置（诊所信息 / 效期预警天数 / 向导完成标记）：与系统设置页共享同一份缓存
  const { data: appSettings } = useQuery({
    queryKey: queryKeys.appSettings,
    queryFn: getAppSettings,
    staleTime: 5 * 60 * 1000,
  });

  // 首次使用向导：全新安装（无患者无处方）且未完成过向导时弹出
  const { data: freshInstall } = useQuery({
    queryKey: queryKeys.freshInstall,
    queryFn: isFreshInstall,
    staleTime: Infinity,
  });
  const [wizardOpen, setWizardOpen] = useState(false);
  const [wizardStep, setWizardStep] = useState(0);
  const [wizClinicName, setWizClinicName] = useState('');
  const [wizClinicAddress, setWizClinicAddress] = useState('');
  const [wizClinicPhone, setWizClinicPhone] = useState('');
  const [wizExpiryDays, setWizExpiryDays] = useState<number>(30);
  // 向导第 3 步「安全保护」：选填，填写则启用应用锁
  const [wizPin, setWizPin] = useState('');
  const [wizPinConfirm, setWizPinConfirm] = useState('');
  const [wizSaving, setWizSaving] = useState(false);
  const wizardHandledRef = useRef(false);

  useEffect(() => {
    if (wizardHandledRef.current) return;
    if (freshInstall === undefined || appSettings === undefined) return;
    const done = appSettings.find((s) => s.key === 'first_run_done')?.value === '1';
    if (freshInstall && !done) {
      setWizardOpen(true);
      setWizardStep(0);
    }
    wizardHandledRef.current = true;
  }, [freshInstall, appSettings]);

  // 向导打开时回填已有设置，避免重复录入（例如门诊信息已在设置页填过）
  useEffect(() => {
    if (!wizardOpen || !appSettings) return;
    const read = (key: string) => appSettings.find((s) => s.key === key)?.value ?? '';
    setWizClinicName(read('clinic_name'));
    setWizClinicAddress(read('clinic_address'));
    setWizClinicPhone(read('clinic_phone'));
    const days = Number(read('expiry_warn_days'));
    setWizExpiryDays(Number.isFinite(days) && days > 0 ? Math.min(365, Math.round(days)) : 30);
  }, [wizardOpen, appSettings]);

  const goWizardNext = () => setWizardStep((s) => Math.min(s + 1, 3));
  const goWizardPrev = () => setWizardStep((s) => Math.max(s - 1, 0));

  const saveWizClinic = async (): Promise<boolean> => {
    try {
      const days = Math.min(365, Math.max(1, Math.round(wizExpiryDays) || 30));
      await setAppSetting('clinic_name', wizClinicName.trim());
      await setAppSetting('clinic_address', wizClinicAddress.trim());
      await setAppSetting('clinic_phone', wizClinicPhone.trim());
      await setAppSetting('expiry_warn_days', String(days));
      return true;
    } catch (e) {
      message.error(`保存诊所信息失败：${formatError(e)}`);
      return false;
    }
  };

  /**
   * 结束向导。
   * - skip=true：用户主动跳过/关闭，仅写入 first_run_done 标记；
   * - skip=false：保存诊所信息 + 预警天数；第 3 步填写了 PIN 则一并启用应用锁
   *   （成功后展示一次性恢复码），失败则留在向导可重试或清空 PIN 放弃。
   * 标记写入失败也不阻塞主界面：关闭向导并提示稍后在设置页重试。
   */
  const finishWizard = async (skip = false) => {
    setWizSaving(true);
    try {
      if (!skip) {
        const saved = await saveWizClinic();
        // 保存失败则留在向导，用户可重试或选择跳过
        if (!saved) return;

        // 可选安全保护：填写了 PIN 才启用
        let recovery = '';
        if (wizPin.trim()) {
          if (!/^\d{4,12}$/.test(wizPin.trim())) {
            message.error('应用锁 PIN 需为 4~12 位数字，可清空后跳过该步');
            return;
          }
          if (wizPin !== wizPinConfirm) {
            message.error('两次输入的 PIN 不一致，请检查后重试');
            return;
          }
          recovery = await setupSecurityLock(wizPin.trim());
        }

        await setAppSetting('first_run_done', '1');
        await queryClient.invalidateQueries({ queryKey: queryKeys.appSettings });
        setWizardOpen(false);
        if (recovery) {
          message.success('基础设置完成，应用锁已启用');
          showRecoveryCodeModal(modal, recovery);
        } else {
          message.success('基础设置完成，开始使用吧');
        }
      } else {
        await setAppSetting('first_run_done', '1');
        await queryClient.invalidateQueries({ queryKey: queryKeys.appSettings });
        setWizardOpen(false);
        message.success('已跳过向导，可随时在「系统设置」补充诊所信息');
      }
    } catch (e) {
      if (!skip && wizPin.trim()) {
        // 应用锁设置失败：留在向导，用户可重试或清空 PIN
        message.error(`设置应用锁失败：${formatError(e)}，可重试或清空 PIN 后跳过`);
        return;
      }
      // 标记失败不阻塞主界面：关闭向导，仅提示
      setWizardOpen(false);
      message.warning(`向导状态保存失败：${formatError(e)}，可稍后在「系统设置」重试`);
    } finally {
      setWizSaving(false);
    }
  };

  // 路由切换时内容区回到顶部（滚动容器是 Content，须手动复位）
  useEffect(() => {
    contentRef.current?.scrollTo({ top: 0 });
  }, [location.pathname]);

  // 带未保存拦截的跳转：侧栏菜单点击与 Ctrl+1~9 快捷键共用，
  // 开处方页有未保存内容时确认后跳转，避免任何导航路径静默丢失录入
  const navigateWithGuard = useCallback(
    (target: string) => {
      if (target === location.pathname) return;
      if (hasUnsavedChanges()) {
        modal.confirm({
          title: '存在未保存的处方内容',
          content: '离开当前页面后未保存的处方明细将丢失，确定要离开吗？',
          okText: '离开',
          cancelText: '留在此页',
          okButtonProps: { danger: true },
          onOk: () => navigate(target),
        });
      } else {
        navigate(target);
      }
    },
    [navigate, location.pathname, modal],
  );

  // 全局快捷键：Ctrl+1~9 切换页面；F1 打开帮助
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'F1') {
        e.preventDefault(); // 阻止浏览器/WebView 默认帮助行为
        setHelpOpen((v) => !v);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey) {
        const n = Number(e.key);
        if (Number.isInteger(n) && n >= 1 && n <= NAV_ITEMS.length) {
          e.preventDefault();
          // 弹窗打开时不切页，避免确认框下的误触导致用户丢失录入内容
          if (document.querySelector('.ant-modal-wrap:not([style*="display: none"])')) return;
          navigateWithGuard(NAV_ITEMS[n - 1].key);
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [navigateWithGuard]);

  // 备份提醒：距最近一次备份超过 7 天（或从未备份）时提示，商业数据安全标配
  useEffect(() => {
    const timer = setTimeout(() => {
      listBackups()
        .then((entries) => {
          const latest = entries
            .map((b) => b.created_at)
            .sort()
            .at(-1);
          const stale =
            !latest ||
            Date.now() - new Date(latest.replace(' ', 'T')).getTime() > 7 * 24 * 3600 * 1000;
          if (!stale) return;
          modal.confirm({
            title: latest ? '数据库备份已超过 7 天' : '尚未创建过数据库备份',
            width: 460,
            content: (
              <Typography.Paragraph type="secondary" style={{ marginBottom: 0 }}>
                备份可在意外断电、误删等情况下恢复全部经营数据。建议每周至少备份一次，
                备份文件保存在应用数据目录的 backups/ 子目录中。
              </Typography.Paragraph>
            ),
            okText: '前往备份',
            cancelText: '稍后',
            onOk: () => navigate('/settings'),
          });
        })
        .catch(() => {
          // 提醒失败不影响使用
        });
    }, 5000);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 启动时静默检查更新：仅触发一次，失败不提示
  useEffect(() => {
    let cancelled = false;
    // 延迟 1.5s，避免与首屏数据请求争抢网络
    const timer = setTimeout(() => {
      checkAndDownloadSilently(APP_VERSION)
        .then((result) => {
          if (cancelled) return;
          if (!result.has_update) return;
          const info = result.info;
          if (result.downloaded_path) {
            // 已下载完成：弹窗询问是否立即静默安装
            modal.confirm({
              title: '发现新版本，已下载完成',
              width: 520,
              content: (
                <div>
                  <Paragraph>
                    <Text strong>新版本：</Text>
                    <Tag color="blue">v{info.version}</Tag>
                    <Text type="secondary" style={{ marginLeft: 8 }}>
                      当前 v{APP_VERSION}
                    </Text>
                  </Paragraph>
                  {info.file_size > 0 && (
                    <Paragraph type="secondary" style={{ marginBottom: 8 }}>
                      安装包大小：{formatFileSize(info.file_size)}
                    </Paragraph>
                  )}
                  <Paragraph type="secondary" style={{ marginBottom: 0 }}>
                    点击「立即更新」将自动静默安装并重启应用，期间请勿关闭程序。
                  </Paragraph>
                  {legacyInstallRef.current?.running_from_legacy && (
                    <Paragraph type="warning" style={{ marginBottom: 0 }}>
                      提示：本次更新将切换为免管理员安装方式（安装到当前用户目录）。
                      更新完成后请从新的桌面/开始菜单图标启动；旧图标可按提示清理。
                    </Paragraph>
                  )}
                </div>
              ),
              okText: '立即更新',
              cancelText: '稍后',
              onOk: async () => {
                setInstalling(true);
                try {
                  await installUpdate(result.downloaded_path, true);
                  // 静默安装已启动，后端会在 500ms 后调用 app.exit(0)
                  message.info('正在静默安装并退出，请稍候...');
                } catch (e) {
                  setInstalling(false);
                  message.error(`启动安装失败：${formatError(e)}`);
                }
              },
            });
          } else {
            // 有新版本但下载失败：仅提示用户到 Settings 页手动操作
            message.info(
              `发现新版本 v${info.version}，自动下载失败，请到「系统设置」手动下载`,
              6,
            );
          }
        })
        .catch((err) => {
          // 静默失败：不干扰用户启动，但输出 console.warn 便于开发者排查
          console.warn('[updater] 静默更新检查失败:', err);
        });
    }, 1500);

    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 旧版残留清理引导：已在运行新版且检测到旧版（管理员安装）残留时，一次性提示
  useEffect(() => {
    if (!legacyInstall || legacyInstall.running_from_legacy) return;
    if (localStorage.getItem('legacy-cleanup-dismissed') === '1') return;
    const dismiss = () => localStorage.setItem('legacy-cleanup-dismissed', '1');
    modal.confirm({
      title: '检测到旧版本残留',
      width: 500,
      content: (
        <div>
          <Paragraph>
            发现旧版（{legacyInstall.display_version || '未知版本'}）安装在{' '}
            <Text strong>{legacyInstall.install_location || '旧目录'}</Text>。
            新版本已改为免管理员安装方式，旧版本不会再被更新。
          </Paragraph>
          <Paragraph type="secondary" style={{ marginBottom: 0 }}>
            建议打开系统「安装的应用」面板，卸载列表中的旧版本「中药材销售管理系统」
            以免混淆。选择"暂不"后此提示不再出现。
          </Paragraph>
        </div>
      ),
      okText: '打开系统卸载面板',
      cancelText: '暂不，不再提示',
      onOk: async () => {
        try {
          await openUninstallPanel();
        } catch (e) {
          message.error(formatError(e));
        }
        dismiss();
      },
      onCancel: dismiss,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [legacyInstall]);

  const selectedKey = useMemo(() => {
    const path = location.pathname;
    const matched = NAV_ITEMS.filter(
      (item) => path === item.key || (item.key !== '/' && path.startsWith(item.key)),
    );
    return matched.length > 0 ? matched[matched.length - 1].key : '/';
  }, [location.pathname]);

  // 根据选中项自动展开所属分组
  useEffect(() => {
    const groupOfSelected = MENU_GROUPS.find((g) =>
      g.children.some((c) => c === selectedKey),
    );
    if (groupOfSelected && !openKeys.includes(groupOfSelected.key)) {
      setOpenKeys((prev) => [...prev, groupOfSelected.key]);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedKey]);

  const buildMenuItems = useMemo((): MenuProps['items'] => {
    const findItem = (key: string) => NAV_ITEMS.find((i) => i.key === key)!;

    const items: NonNullable<MenuProps['items']> = [
      {
        key: '/',
        icon: findItem('/').icon,
        label: findItem('/').label,
      },
      ...MENU_GROUPS.map((g) => ({
        key: g.key,
        label: g.label,
        children: g.children.map((k) => ({
          key: k,
          icon: findItem(k).icon,
          label: findItem(k).label,
        })),
      })),
      {
        key: '/settings',
        icon: findItem('/settings').icon,
        label: findItem('/settings').label,
      },
    ];
    return items;
    // NAV_ITEMS/MENU_GROUPS 为模块级常量，无需入依赖；跳转统一走 Menu onClick（navigateWithGuard）
  }, []);

  const currentLabel = NAV_ITEMS.find((item) => item.key === selectedKey)?.label ?? '首页概览';

  return (
    // 高度锁定为视口：滚动只发生在 Content 内，侧边栏/顶栏保持固定
    <Layout style={{ height: '100vh', overflow: 'hidden' }}>
      <Sider
        width={208}
        collapsedWidth={64}
        collapsible
        collapsed={collapsed}
        onCollapse={setCollapsed}
        trigger={null}
        className="tcm-sider"
      >
        <div className={`tcm-logo${collapsed ? ' tcm-logo-collapsed' : ''}`}>
          <div className="tcm-logo-icon">本</div>
          {!collapsed && (
            <div className="tcm-logo-text">
              中药材
              <br />
              销售管理系统
            </div>
          )}
        </div>
        <Menu
          mode="inline"
          selectedKeys={[selectedKey]}
          openKeys={collapsed ? [] : openKeys}
          onOpenChange={(keys) => setOpenKeys(keys as string[])}
          onClick={({ key }) => navigateWithGuard(String(key))}
          items={buildMenuItems}
          style={{ borderRight: 0 }}
          inlineCollapsed={collapsed}
        />
      </Sider>
      <Layout>
        <Header className="tcm-header">
          <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
            <Button
              type="text"
              icon={collapsed ? <MenuUnfoldOutlined /> : <MenuFoldOutlined />}
              onClick={() => setCollapsed(!collapsed)}
              className="tcm-collapse-btn"
            />
            <span className="tcm-header-title">{currentLabel}</span>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
            <span className="tcm-header-date">{formatToday()}</span>
            <Button
              type="text"
              icon={<QuestionCircleOutlined />}
              onClick={() => setHelpOpen(true)}
              title="键盘快捷键（F1）"
              className="tcm-collapse-btn"
            />
            <Button
              type="text"
              icon={themeMode === 'light' ? <BulbOutlined /> : <BulbFilled />}
              onClick={toggleTheme}
              title={themeMode === 'light' ? '切换到深色模式' : '切换到浅色模式'}
              className="tcm-collapse-btn"
            />
          </div>
        </Header>
        {/* scrollbar-gutter: stable —— 预留滚动条槽位，页面间切换时内容区宽度不再跳变 */}
        <Content ref={contentRef} style={{ overflow: 'auto', scrollbarGutter: 'stable' }}>
          <Outlet />
        </Content>
      </Layout>

      {/* 静默安装中遮罩：后端 spawn 安装程序后约 500ms 调用 app.exit(0) */}
      {installing && (
        <div
          style={{
            position: 'fixed',
            inset: 0,
            background: 'rgba(0, 0, 0, 0.45)',
            display: 'flex',
            flexDirection: 'column',
            alignItems: 'center',
            justifyContent: 'center',
            zIndex: 9999,
            color: '#fff',
          }}
        >
          <Spin size="large" />
          <div style={{ marginTop: 16, fontSize: 15 }}>正在静默安装新版本并退出...</div>
          <div style={{ marginTop: 4, fontSize: 12, opacity: 0.7 }}>请勿关闭程序</div>
        </div>
      )}

      {/* 帮助与关于弹窗（F1 / 顶栏问号触发） */}
      <Modal
        title="帮助与关于"
        open={helpOpen}
        onCancel={() => setHelpOpen(false)}
        footer={null}
        width={480}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            gap: 12,
            padding: '12px 16px',
            marginBottom: 16,
            background: 'var(--primary-light)',
            borderRadius: 'var(--radius-md)',
          }}
        >
          <div className="tcm-logo-icon" style={{ width: 40, height: 40, fontSize: 22 }}>
            本
          </div>
          <div>
            <div style={{ fontWeight: 600, fontFamily: 'var(--font-display)' }}>
              中药材销售管理系统
            </div>
            <div style={{ fontSize: 12, color: 'var(--text-muted)' }}>
              版本 v{APP_VERSION} · 数据存储于本机，不经云端传输
            </div>
          </div>
        </div>
        <Table
          rowKey="key"
          size="small"
          pagination={false}
          dataSource={SHORTCUT_LIST}
          columns={[
            {
              title: '快捷键',
              dataIndex: 'key',
              key: 'key',
              width: 150,
              render: (v: string) => <Typography.Text keyboard>{v}</Typography.Text>,
            },
            { title: '功能', dataIndex: 'desc', key: 'desc' },
          ]}
        />
        <Typography.Paragraph type="secondary" style={{ marginTop: 12, marginBottom: 0, fontSize: 12 }}>
          提示：Ctrl+1 对应菜单第一项「首页概览」，依次类推至 Ctrl+9「系统设置」。
          数据备份与软件更新位于「系统设置」页。
        </Typography.Paragraph>
      </Modal>

      {/* 首次使用向导：三步完成诊所信息与库存预警设置（可跳过，之后随时可在设置页修改） */}
      <Modal
        title="欢迎使用中药材销售管理系统"
        open={wizardOpen}
        onCancel={() => void finishWizard(true)}
        closable={!wizSaving}
        maskClosable={false}
        keyboard={false}
        width={520}
        footer={[
          <Button
            key="skip"
            type="link"
            disabled={wizSaving}
            onClick={() => void finishWizard(true)}
          >
            {wizardStep === 0 ? '跳过向导' : '取消'}
          </Button>,
          <Button key="prev" disabled={wizardStep === 0 || wizSaving} onClick={goWizardPrev}>
            上一步
          </Button>,
          wizardStep < 3 ? (
            <Button key="next" type="primary" onClick={goWizardNext}>
              下一步
            </Button>
          ) : (
            <Button
              key="done"
              type="primary"
              loading={wizSaving}
              onClick={() => void finishWizard(false)}
            >
              完成
            </Button>
          ),
        ]}
      >
        <Steps
          size="small"
          current={wizardStep}
          items={[
            { title: '诊所信息' },
            { title: '预警设置' },
            { title: '安全保护' },
            { title: '完成' },
          ]}
          style={{ marginBottom: 24 }}
        />
        {wizardStep === 0 && (
          <Space direction="vertical" size={12} style={{ width: '100%' }}>
            <Typography.Paragraph type="secondary" style={{ marginBottom: 0 }}>
              以下信息会打印在处方单抬头上，可稍后在「系统设置」中修改。
            </Typography.Paragraph>
            <Input
              placeholder="诊所名称，例如：仁和中医诊所"
              value={wizClinicName}
              maxLength={50}
              allowClear
              onChange={(e) => setWizClinicName(e.target.value)}
            />
            <Input
              placeholder="诊所地址（选填）"
              value={wizClinicAddress}
              maxLength={100}
              allowClear
              onChange={(e) => setWizClinicAddress(e.target.value)}
            />
            <Input
              placeholder="联系电话（选填）"
              value={wizClinicPhone}
              maxLength={30}
              allowClear
              onChange={(e) => setWizClinicPhone(e.target.value)}
            />
          </Space>
        )}
        {wizardStep === 1 && (
          <Space direction="vertical" size={12} style={{ width: '100%' }}>
            <Typography.Paragraph type="secondary" style={{ marginBottom: 0 }}>
              库存批次距离到期不足该天数时，首页与库存页会提前预警，便于优先销售近效期药材。
            </Typography.Paragraph>
            <Space>
              <span>预警天数</span>
              <InputNumber
                min={1}
                max={365}
                precision={0}
                value={wizExpiryDays}
                onChange={(v) => setWizExpiryDays(typeof v === 'number' ? v : 30)}
                addonAfter="天"
                style={{ width: 140 }}
              />
            </Space>
          </Space>
        )}
        {wizardStep === 2 && (
          <Space direction="vertical" size={12} style={{ width: '100%' }}>
            <Typography.Paragraph type="secondary" style={{ marginBottom: 0 }}>
              启用后每次启动都需要输入 PIN 码解锁，保护患者档案与经营数据。
              此步可跳过，之后可在「系统设置 → 数据安全」随时启用。
            </Typography.Paragraph>
            <Input.Password
              placeholder="PIN 码（4~12 位数字，选填）"
              value={wizPin}
              maxLength={12}
              inputMode="numeric"
              onChange={(e) => setWizPin(e.target.value.replace(/\D/g, ''))}
            />
            <Input.Password
              placeholder="再次输入 PIN 码确认"
              value={wizPinConfirm}
              maxLength={12}
              inputMode="numeric"
              onChange={(e) => setWizPinConfirm(e.target.value.replace(/\D/g, ''))}
            />
            <Typography.Text type="secondary" style={{ fontSize: 12 }}>
              启用成功会生成 8 位恢复码（忘记 PIN 时唯一的重置方式），请提前准备纸笔记录。
            </Typography.Text>
          </Space>
        )}
        {wizardStep === 3 && (
          <Space direction="vertical" size={8} style={{ width: '100%' }}>
            <Typography.Paragraph style={{ marginBottom: 0 }}>
              点击「完成」保存以上设置并关闭向导。
            </Typography.Paragraph>
            <Typography.Text type="secondary">
              诊所：{wizClinicName.trim() || '未填写'} · 库存预警：{wizExpiryDays} 天 · 应用锁：
              {wizPin.trim() ? '启用' : '未启用'}
            </Typography.Text>
            <Typography.Text type="secondary">
              向导只会在全新安装后出现一次，之后可在「系统设置」页随时修改。
            </Typography.Text>
          </Space>
        )}
      </Modal>
    </Layout>
  );
}
