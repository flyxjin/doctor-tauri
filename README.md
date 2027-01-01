# 中药材销售管理系统 V1.24.2

> 面向中医诊所 / 中药房的桌面端开方与销售管理软件，内置 488 味药材库、169 张经典方剂模板、十八反十九畏配伍禁忌实时预警、患者过敏史冲突检测、批次效期 FEFO 出库、收款登记与日结冲正。

基于 **Tauri 2.x + React 19 + Rust** 构建，安装包仅 3 MB，启动秒开，原生 Windows 体验。

---

## 截图与特性

- **首页看板**：今日营收与处方数横幅、**今日应复诊提醒（含逾期，开方时设定周期）**、近 7 天营收趋势、低库存预警（带「去入库」直达）、最近 5 张处方（双击跳转详情）
- **药材管理**：488 味内置中药材（含别名、分类、药性、归经、功效、主治、用法、用量、禁忌、备注）、按分类筛选、CSV / Excel (.xlsx) 批量导入导出、详情 Drawer
- **智能开方**：药材检索（**键盘 ↑↓ 选药 + Enter 加药**，支持**拼音码**全拼/首字母）+ 169 张经典方剂与**「我的方剂」个人模板**一键导入 + **帖数（剂数）与煎服法** + 十八反十九畏自动预警 + **患者过敏史冲突检测（存在禁忌/过敏时强制二次复核确认，后端兜底 + 审计日志）** + **重名患者显式提示** + 默认剂量从 `dosage` 字段解析 + **复诊提醒（N 天后应诊，看板自动汇总）** + 未保存处方切换页面/菜单拦截确认
- **库存管理**：批次 + 效期管理、FEFO 近效期优先出库、入库/出库 Modal 带余量提示、**单价行内编辑 + 按分类批量调价**、低/零库存行背景高亮、库存变更历史 Drawer、效期预警横幅（预警天数 1~365 可配）
- **处方历史**：日期范围 + 关键字后端筛选、处方打印、删除自动按批次精确回扣库存并作废关联收款（作废记录保留，不物理删除）、**收款作废（账务冲正，原因留痕，可重新收款修正）**、**收款日结单打印（诊所抬头 + 已收/待收/作废三栏汇总）**、CSV 导出、复制到处方（复诊一键带入原方）
- **销售统计**：5 种时间范围 + 纯 SVG 销售趋势折线图（销售额 + 处方数双线）、热销药材 TOP10、**医师开方量 TOP20**、CSV 导出
- **患者档案**：患者 CRUD + 过敏史 + 既往病史、详情 Drawer 展示历史处方 + 消费统计 + 复诊一键复制处方
- **系统设置**：首次使用向导（诊所信息 / 应用锁 / 完成标记）+ 数据备份与还原（SHA256 校验）+ 每 6 小时检查一次、当天无备份时自动创建（失败界面提示，保留 14 份自动备份）+ 超期提醒、操作日志查询（类型 + 日期范围筛选）、Gitee 无感自动更新（静默下载 + 下载后 SHA256 完整性校验 + 弹窗提示安装）、帮助/关于弹窗（F1）
- **数据安全**：启动应用锁（PIN 门禁，PBKDF2 哈希存储，连错 5 次锁定 5 分钟且重启不可绕过，8 位恢复码找回）+ 备份文件 Windows DPAPI 加密（绑定当前 Windows 账户，复制到其他电脑无法解密）+ 无清单备份拒绝还原
- **安全加固**：CSP 策略、SQL 全参数化、路径遍历防护、**金额全链路整数分存储与服务端重算（v1.18.0）**、CRUD 全事务原子化、处方删除按批次精确回扣、更新包 SHA256 校验 + 下载源白名单 + 安装程序路径校验、CSV 公式注入防护（前后端）

> **个人信息保护（PIPL）**：患者姓名、电话、过敏史属于敏感个人信息；本系统数据仅保存在本机 SQLite 数据库，不上传云端。建议启用应用锁（PIN）与备份文件加密（Windows DPAPI），禁止在共用机器上直接读取数据库文件；使用者（诊所/个人）对终端安全与个人信息处理合规负责。

---

## 技术栈

| 层 | 技术 | 说明 |
|----|------|------|
| 后端 | Rust + Tauri 2.x | `#[tauri::command]` 暴露 57 个 IPC 命令 |
| 数据库 | rusqlite (bundled SQLite) | WAL 模式 + 5 项 PRAGMA 优化，12 张业务表 |
| 前端 | React 19 + TypeScript 严格模式 | 函数组件 + Hooks |
| UI 库 | Ant Design 5.x | 中文 locale，路由懒加载，侧边栏可折叠 |
| 状态 | TanStack Query 5 | 服务端状态 + 自动失效 + staleTime 分级缓存 |
| 构建 | Vite 7 | 生产产物分包：antd / react / query / icons / date 五 vendor chunk |
| 测试 | Vitest + cargo test | 前端 122 测试 + 后端 130 测试（V1.24.0 定稿实测） |

---

## 快速开始

### 环境要求

- **Node.js** ≥ 20.19（与 `package.json` 的 `engines` 一致）
- **Rust** ≥ 1.70（推荐 stable-msvc 工具链，GNU 工具链构建可通过但测试 exe 运行报 `STATUS_ENTRYPOINT_NOT_FOUND`）
- Windows 10/11 x64（需 WebView2 Runtime，Win11 自带）

### 开发模式

```powershell
npm install
npm run tauri:dev
```

首次启动需编译 Rust 依赖（约 3-5 分钟），后续启动 < 30 秒。前端热更新即时生效。

### 生产构建

```powershell
npm run tauri:build
```

产物位置：
- **NSIS 安装包**：`src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/中药材销售管理系统_1.24.2_x64-setup.exe`（约 3 MB）
- **便携 EXE**：`src-tauri/target/x86_64-pc-windows-msvc/release/medicine-system.exe`（约 7 MB）

> NSIS 安装包采用 `currentUser` 模式（v1.12.0 起），安装到当前用户的应用目录（**无需管理员权限**，更新全程免 UAC 弹窗），简体中文向导，支持 `/S` 静默安装参数。旧版（v1.11.0 及之前）为 `perMachine` 全机安装，升级后软件会自动检测旧版残留并引导清理。

### 版本号同步

版本号以 `package.json` 为单一事实源（SSOT），通过 `scripts/sync-version.mjs` 自动同步到：

```
package.json → src-tauri/Cargo.toml / install.bat / distrib/install.bat
```

修改版本号后执行：

```powershell
npm run version:sync
```

---

## 功能模块详解

### 1. 首页概览（Dashboard）

- 今日营收、今日处方数、药材总数、低库存品种数四张统计卡片
- 低库存预警列表（点击「去入库」直达库存管理）
- 最近 5 张处方快速查看（双击跳转历史页并自动打开详情）
- 四个快捷操作入口：开处方 / 新增药材 / 库存管理 / 批量导入

### 2. 药材管理（MedicineList）

- 内置 488 味中药材（含别名、分类、药性、归经、功效、主治、用法、用量、禁忌、备注）
- 按名称 / 别名 / 功效 / 主治模糊搜索
- 按分类（补虚药 / 清热药 / 解表药等 19 类）+ 药性筛选
- 新增 / 编辑 / 删除（删除前自动检查处方引用，被引用时禁止删除）
- 详情 Drawer（双击行或点击「详情」按钮）展示完整药材信息
- 一键导出全量药材 CSV（UTF-8 BOM，Excel 直接打开）

### 3. 开处方（Prescription）

- 左侧药材搜索面板：支持拼音码（全拼/首字母，如 dh→大黄/当归）/ 汉字 / 别名检索
- 右侧处方编辑：数量、单价可编辑，**帖数（剂数）与煎服法**，小计与总金额实时计算
- **患者姓名 AutoComplete**：选中已有患者自动回填年龄/性别/过敏史
- **过敏史冲突检测**：实时校验处方药材与患者过敏史，区分「药材名直接匹配」与「禁忌字段提及」两种命中
- **默认剂量解析**：从 `Medicine.dosage` 字段（如"3-9g"）解析推荐起始用量取下限，无法解析时回退 10g
- **复诊提醒**：开方时可选"N 天后复诊"，首页看板按患者最新一张处方自动汇总今日应诊/逾期名单，复诊开新方自动清除旧提醒
- **重名患者提示**：姓名与多位档案重名时显式提示"本处方将不关联具体档案"
- **配伍禁忌预警**：中医十八反（44 对，含芍药/诸参/贝母变体）+ 十九畏（10 对），双向「包含」匹配兼容炮制前后缀（如「生甘草」匹配「甘草」）
- **经典方剂模板**：169 张经典方（四君子汤、六味地黄丸、小柴胡汤等）一键导入，自动匹配药材；**「另存为我的方剂」**沉淀个人常用方（同名覆盖）
- **处方明细库存余量**：每味药下方显示当前库存，不足时红色预警
- 保存处方时按 单帖用量 × 帖数 跨批次 FEFO 扣减库存（事务保证，库存不足自动回滚）
- 总金额以整数分由服务端重算（Σ 单帖金额 × 帖数），不信任前端传入

### 4. 库存管理（Inventory）

- 四张统计卡片：在库品种、低库存预警、零库存、库存总价值（按药材去重，不因多批次重复计数）
- Segmented 筛选：全部 / 低库存 / 零库存 / 近效期
- **批次 + 效期管理**：一药多批次，每批次独立记录 batch_no / production_date / expiry_date
- **FEFO 近效期优先出库**：出库时自动按「近效期 → 无效期 → 入库时间」顺序跨批次扣减
- 入库 / 出库 Modal：操作人、备注、数量校验、批次号/生产日期/效期录入、库存余量提示
- **库存变更历史 Drawer**：点击「历史」按钮查看该药材所有出入库记录，支持类型颜色标识（入库=绿、出库=橙、退库=蓝）
- **效期预警横幅**：近 N 天（缺省 30，可在设置页 1~365 配置）到期/已过期批次红色标签提示
- **单价行内编辑 + 按分类批量调价**：批次单价直接在表格里改；「按分类调价」支持设为固定价或按现价上下浮动（-95% ~ 500%），专治种子数据的假价格落地
- **行背景高亮**：低库存行橙色背景、零库存行红色背景
- 一键导出当前筛选结果 CSV

### 5. 处方历史（History）

- **后端日期范围筛选**：RangePicker 选择起止日期，后端 SQL `date(created_at) BETWEEN` 过滤
- 患者姓名 / 诊断关键字搜索
- 处方详情 Drawer：药材明细表 + 总金额 + 配伍禁忌提示
- **复制到处方**：一键复制原方到处方页，复诊时调整剂量或换药后保存为新处方（sessionStorage 跨页传输，读后即清）
- **收款作废与冲正**：已收处方可作废收款（原因必填留痕），处方回到待收，重新收款即完成金额修正；作废记录长期保留供对账
- **收款日结单打印**：诊所抬头 + 已收/待收/作废汇总 + 按方式小计 + 明细 + 签字栏，走系统打印对话框可另存 PDF
- 删除处方：事务内按 `prescription_item_batches` 关联表逐批次精确回扣库存
- 打印处方：iframe srcdoc 方案，HTML 转义防 XSS
- 处方号列固定左侧，操作列固定右侧，横向滚动不丢列
- CSV 导出当前筛选结果

### 6. 销售统计（Statistics）

- 5 种时间范围快捷切换：今日 / 本周 / 本月 / 本季 / 本年 + 自定义 RangePicker
- 营收、处方数、药材消耗总览
- **纯 SVG 销售趋势折线图**（零依赖）：销售额（朱砂红+面积填充）与处方数（草本绿）双折线，支持悬停查看数值、自动刻度、X 轴日期智能间隔
- 热销药材 TOP10 横向条形图
- 每日趋势明细表格
- CSV 导出（汇总信息头 + 每日趋势 + TOP10）

### 7. 患者档案（Patients）

- 患者 CRUD：姓名、性别、年龄、电话、地址、过敏史、既往病史、备注
- 详情 Drawer：历史处方列表 + 消费统计（总消费 / 处方数 / 首次就诊 / 末次就诊）
- **复诊一键复制处方**：详情页处方历史表格新增「复制」按钮，闭合患者复诊业务流程
- 通过 `patient_id` 外键与处方表关联（v1.8.0 迁移 012；改名自动同步历史处方姓名快照，无档案/重名的历史数据回退姓名匹配）
- CSV 导出

### 8. 批量导入（BatchImport）

- CSV 文件格式：16 字段（name, alias, category, ..., quantity, unit, price, min_stock）
- **N+1 查询优化**：循环前 `SELECT ... WHERE name IN (...)` 一次性预查所有已存在药材到 HashMap，循环内 O(1) 查找
- 预览表格：红色行表示数据问题
- 实时进度 + 错误日志
- UPSERT 语义：同名药材自动新建批次行（保留历史批次），不会覆盖库存；默认遇错整体回滚，重复导入按批次键去重、不会重复累加库存
- 批次号冲突修复：同一批次时间戳内多行导入追加 `row_no` 区分

### 9. 系统设置（Settings）

- **首次使用向导**：全新安装首次启动引导配置诊所信息与应用锁（可跳过），完成标记防重复弹出
- **数据安全**：启动应用锁（PIN 4~12 位、连错 5 次锁定 5 分钟、8 位恢复码找回）、备份文件加密开关（DPAPI，默认开启）
- **版本信息**：当前版本 + 最新版本对比 + 更新日志
- **无感自动更新**：启动后延迟 1.5s 后台静默检查 Gitee Release，发现新版本流式下载到 `%APPDATA%/com.medicine.system/downloads/`，下载完成后弹窗提示"立即更新"，用户确认后调用 NSIS 静默安装（`/S`）+ 应用自动退出
- **手动更新路径**：手动点击"启动安装程序"显式走 NSIS 安装向导 UI
- **数据备份**：一键创建备份（默认 DPAPI 加密 + SHA256 校验），备份列表支持还原与删除，还原强制要求清单校验
- **操作日志**：操作记录查询，按类型 + 日期范围筛选，颜色标识

---

## 数据库设计

数据库文件位于 `%APPDATA%\com.medicine.system\medicine_system.db`，12 张业务表 + 1 张迁移追踪表。**应用锁配置（PIN/恢复码哈希、锁定状态）、备份加密开关、诊所抬头、效期预警天数均存于 `app_settings` 键值表**；金额列全链路为整数分（v1.18.0 迁移 018，1 元 = 100 分）；备份文件（含每日自动备份）默认以 Windows DPAPI 加密，主数据库文件本身暂为明文（整库加密规划中）。

| 表名 | 用途 |
|------|------|
| `medicines` | 药材信息（名称 / 别名 / 分类 / 药性 / 功效等 12 字段） |
| `inventory` | 库存记录（批次号 / 数量 / 单位 / 单价分 / 最低库存 / 生产日期 / 效期） |
| `prescriptions` | 处方主表（患者外键与信息快照 / 诊断 / 总金额分 / 开方日期 / 帖数 / 煎服法 / 复诊天数） |
| `prescription_items` | 处方明细（药材 / 单帖用量 / 单价分 / 小计分 / 批次 ID） |
| `prescription_item_batches` | 处方明细与批次扣减关联表（逐批次精确回扣） |
| `inventory_history` | 库存变更历史（入库 / 出库 / 退库 + 操作人 + 金额分） |
| `patients` | 患者档案（姓名 / 性别 / 年龄 / 过敏史 / 病史等） |
| `operation_logs` | 操作日志（CREATE / UPDATE / DELETE / STOCK / IMPORT） |
| `payments` | 收款记录（实收金额分 / 方式 / 操作人 / 收款时间 + 作废审计字段，一处方一条） |
| `app_settings` | 应用键值配置（诊所抬头 / 效期预警天数 / 应用锁 / 加密开关 / 向导标记） |
| `my_templates` | 「我的方剂」个人模板（同名覆盖） |
| `schema_migrations` | SQL 迁移版本追踪（幂等执行） |

迁移脚本位于 `src-tauri/migrations/`（20 个文件，001–020），编译期 `include_str!` 嵌入二进制，启动时自动执行未应用的迁移。

### SQLite 性能优化

```sql
PRAGMA journal_mode = WAL;       -- 读写并发
PRAGMA synchronous = NORMAL;     -- WAL 模式下安全
PRAGMA busy_timeout = 5000;      -- 锁等待 5 秒
PRAGMA cache_size = -8000;       -- 8MB 页缓存
PRAGMA foreign_keys = ON;        -- 外键级联
```

---

## 配伍禁忌规则

完整保留中医十八反、十九畏配伍禁忌规则（共 54 对），源码位于 [compatibility.rs](src-tauri/src/compatibility.rs)：

- **十八反·甘草反甘遂/大戟/海藻/芫花**（4 对）
- **十八反·乌头（川乌/草乌/附子）反贝母/瓜蒌/半夏/白蔹/白及**（20 对）
- **十八反·藜芦反人参/沙参/丹参/玄参/苦参/细辛/芍药**（7 对）
- **临床变体补充**（13 对）：藜芦反白芍/赤芍/党参/西洋参/太子参，乌头类反川贝/浙贝（确保「白芍」「川贝」等临床常用名直接命中）
- **十九畏**（10 对，如硫黄畏朴硝、巴豆畏牵牛、人参畏五灵脂等）

匹配采用「双向包含」策略：`"生甘草"` 匹配 `"甘草"`（炮制前后缀），`"白芍药"` 匹配 `"芍药"`（别名变体）。

---

## 项目结构

```
./                               # 仓库根目录（npm 脚本与 Vite 工程在此）
├── src/                          # React 前端
│   ├── api/tauri.ts              # Tauri invoke 封装（54 个命令封装，唯一 IPC 入口）
│   ├── components/               # EmptyState / ErrorBoundary / LockScreen / StatCard / TrendChart /
│   │                             #   QueryErrorAlert / TemplateSelector / PaymentModal / MoneyInput 等
│   ├── data/                     # 处方模板 JSON
│   ├── hooks/                    # useCrudMutations / useCsvExport / useCopyToPrescription
│   ├── layouts/MainLayout.tsx    # 侧边栏（可折叠）+ 内容区布局 + 全局快捷键 + 向导/更新/备份提醒
│   ├── mocks/tauriMock.ts        # 浏览器演示模式内存后端（拦截 invoke，行为与后端对齐并有测试兜底）
│   ├── pages/                    # 9 个页面
│   │   ├── Dashboard.tsx         # 首页概览
│   │   ├── MedicineList.tsx      # 药材管理
│   │   ├── Prescription.tsx      # 开处方
│   │   ├── Inventory.tsx         # 库存管理
│   │   ├── History.tsx           # 处方历史
│   │   ├── Statistics.tsx        # 销售统计
│   │   ├── Patients.tsx          # 患者档案
│   │   ├── BatchImport.tsx       # 批量导入
│   │   └── Settings.tsx          # 系统设置
│   ├── services/templateService.ts # 方剂模板服务（类型守卫校验 JSON）
│   ├── types/index.ts            # TypeScript 类型定义（与 Rust models.rs 一一对应）
│   └── utils/                    # csv / money（整数分）/ queryKeys（查询键工厂）/ format / print /
│                                 #   inventory / allergy / dosage / unsavedGuard / lockRecovery /
│                                 #   settlementPrint / cacheInvalidation 工具
├── src-tauri/                    # Rust 后端
│   ├── src/
│   │   ├── lib.rs                # 应用入口 + 命令注册（域全路径）
│   │   ├── commands/             # IPC 命令层（按业务域拆分，mod.rs 共享辅助 + re-export）
│   │   │   ├── mod.rs            #   共享辅助（log_operation / 金额整数分工具 / push_audit_day_range 时间口径 / map_*_row）
│   │   │   ├── medicine.rs       #   药材 CRUD
│   │   │   ├── inventory.rs      #   库存（批次/盘点/调价/效期）
│   │   │   ├── stock_ledger.rs   #   库存账本（流水唯一写入 + FEFO 扣减唯一应用）
│   │   │   ├── prescription.rs   #   处方（创建扣减/删除回扣/打印 HTML/配伍检查）
│   │   │   ├── patient.rs        #   患者档案
│   │   │   ├── settings.rs       #   应用设置 / 我的方剂 / 全新安装检测
│   │   │   ├── payment.rs        #   收款 / 作废冲正 / 日结（半开区间）
│   │   │   ├── stats.rs          #   看板（含今日应复诊）/ 销售统计
│   │   │   ├── import_export.rs  #   批量导入 / CSV 导出
│   │   │   ├── logs.rs           #   操作日志
│   │   │   ├── backup.rs         #   备份还原命令层
│   │   │   └── tests.rs          #   跨域集成单测（直调 *_impl 真身，含迁移注册防漏）
│   │   ├── security.rs           # 数据安全：应用锁（PBKDF2 PIN + 恢复码）+ 备份 DPAPI 加解密
│   │   ├── compatibility.rs      # 配伍禁忌引擎（54 对规则）
│   │   ├── db.rs                 # 数据库管理 + 迁移
│   │   ├── models.rs             # 数据模型（金额字段为整数分 *_cents）
│   │   └── updater.rs            # 自动更新（含静默下载）
│   ├── migrations/               # SQL 迁移（20 个文件，001–020）
│   └── tauri.conf.json           # Tauri 配置
├── scripts/                      # sync-version.mjs（版本 SSOT）/ release.mjs（发布预检 + 推送 tag）/
│                                 #   copyright-package.mjs（软著鉴别材料）
├── distrib/                      # 便携版分发目录（install.bat / uninstall.bat）
├── package.json
└── vite.config.ts                # 生产分包配置
```

---

## 测试

### 后端测试（130 个，V1.24.0 定稿实测）

```powershell
cd src-tauri
cargo test --lib
```

测试全部**直接调用命令核心 `*_impl(&Connection)` 真身**（v1.19.0 起，不复写 SQL 模拟）。覆盖：
- 库存出入库事务、批次 FEFO 出库、同批合并、跨批扣减、不足不做部分扣减
- 处方创建扣库存（含帖数放大）+ 不足回滚 + 跨批次删除精确回扣 + 同名多行去重回扣
- 收款校验与作废冲正、日结半开区间口径
- 效期预警查询（相对当天日期 fixture）、低库存跨批聚合、库存总值整数分聚合
- 批量导入 UPSERT、同批次重名走更新
- 配伍禁忌（十八反/十九畏双向包含与变体）
- 数据库迁移与外键（018 整数分迁移含逐表金额比对 fixture）
- 数据安全：PIN 哈希往返与规则、锁定状态机（连错锁定/成功清零）、恢复码流程、DPAPI 加解密与篡改检测、加密备份往返、还原强制清单校验（缺清单/缺校验值/校验不匹配/明文与加密往返）、已启用应用锁时拒绝裸 setup
- 版本比较工具函数、时间口径（业务日期本地墙上时间 / 审计时间戳 UTC 回归）
- 架构防漏：migrations/ 目录与 MIGRATIONS 数组一一对应且顺序一致；库存流水 INSERT 只允许出现在 stock_ledger.rs（`test_history_insert_is_centralized`）

### 前端测试（122 个，V1.24.0 定稿实测）

```powershell
npm run test -- --run
```

覆盖：
- `utils/format.ts` 错误映射、`utils/csv.ts` 解析与生成（引号内换行/公式注入防护）
- `utils/money.ts` 整数分边界换算（formatCents / yuanToCents / parseYuanToCents 与后端同语义）
- `utils/queryKeys.ts` 查询键工厂 golden 形状（键形状即缓存契约）
- `utils/cacheInvalidation.test.ts` 失效域契约（处方/库存/收款域键集钉死）
- `utils/templateService.ts` 方剂模板（类型守卫校验）
- `utils/allergy.ts` 过敏关键词解析与冲突检测、`utils/dosage.ts` 默认剂量解析
- `utils/inventory.ts` 库存聚合与效期状态
- `pages/` 开处方保存流程（患者外键关联/库存拦截）+ 库存盘点
- `components/PaymentModal` 收款弹窗（金额校验/预填/整数分提交）
- `mocks/` 演示模式契约（api ↔ mock ↔ lib.rs **三方对账** + 孤儿命令白名单）与**行为对齐**（帖数扣减/金额重算/不足拦截/精确回扣/配伍双向包含）

### 代码质量

```powershell
npx tsc --noEmit   # TypeScript 严格模式 0 错误
npx eslint src     # 0 错误
cd src-tauri
cargo fmt --check
cargo clippy --lib --tests -- -D warnings
cargo test --lib   # 后端测试（130 个，V1.24.0 定稿实测）
```

### 软著材料生成

```powershell
npm run copyright
```

生成到 `copyright-output/`：`source-listing.html`（源程序鉴别材料，前 30 + 后 30 共 60 页，50 行/页）、`line-count.txt`（源程序量统计）、`manual-print.html`（用户操作手册打印版，含页眉与连续页码）。三个文件均在浏览器中「打印 → 另存为 PDF」后提交，细节见 [docs/软著申请指南.md](docs/软著申请指南.md)。

---

## 开发指南

### 添加新的 Tauri 命令

1. 在对应业务域文件中定义（`src-tauri/src/commands/<域>.rs`，如收款进
   [payment.rs](src-tauri/src/commands/payment.rs)、库存进
   [inventory.rs](src-tauri/src/commands/inventory.rs)）。**约定（v1.19.0 起）**：
   命令壳只做参数解包 + `state.lock()`，业务逻辑进 `*_impl(&Connection, ...)`
   可测核心（Tauri 测试无法构造 `State`，impl 即测试接缝）：

```rust
#[tauri::command]
pub fn my_command(arg: String, state: State<'_, DbState>) -> Result<String, String> {
    let conn = state.lock()?;
    my_command_impl(&conn, arg)
}

/// my_command 的可测核心，供单元测试直接调用
pub(crate) fn my_command_impl(conn: &Connection, arg: String) -> Result<String, String> {
    // 业务逻辑（多写操作用 unchecked_transaction）
    Ok("result".to_string())
}
```

涉及库存变动的写操作统一走 [stock_ledger.rs](src-tauri/src/commands/stock_ledger.rs)
的 `record_stock_change`（流水唯一写入）与 `deduct_stock_fefo`（FEFO 扣减唯一应用），
**勿手写 `inventory_history` 的 INSERT**（防漏守卫测试会拦截）。

2. 在 [lib.rs](src-tauri/src/lib.rs) 以域全路径注册（tauri 命令宏按定义模块解析）：

```rust
.invoke_handler(tauri::generate_handler![
    commands::payment::my_command,
    // ...
])
```

3. 前端调用：

```typescript
import { invoke } from '@tauri-apps/api/core';
const result = await invoke<string>('my_command', { arg: 'value' });
```

4. **同步演示模式**：在 [tauriMock.ts](src/mocks/tauriMock.ts) 补同名 handler，
   契约测试（`tauriMock.contract.test.ts`）会强制校验，遗漏时 CI 失败。

### 添加数据库迁移

1. 创建 `src-tauri/migrations/019_new_feature.sql`（文件名保持升序）
2. 在 [db.rs](src-tauri/src/db.rs) 的 `MIGRATIONS` 数组注册：

```rust
const MIGRATIONS: &[(&str, &str)] = &[
    ("001_init", include_str!("../migrations/001_init.sql")),
    // ...
    ("019_new_feature", include_str!("../migrations/019_new_feature.sql")),
];
```

迁移系统自动执行新迁移，已执行过的跳过（幂等）。

### 发布新版本

仓库采用 **GitHub 为主仓库 → Gitee 镜像** 的同步方式：CI 与 Release 都在 GitHub Actions 运行，Gitee 作为国内下载与客户端更新源（`check_for_update` 读取 Gitee Releases）。

**发布步骤（一条命令）**

```bash
# 1. 更新 package.json 版本号 -> 同步版本锚点 -> 更新 CHANGELOG.md -> 提交
npm run version:sync
npm run copyright
# 编辑 CHANGELOG.md 增加 ## [x.y.z] 条目并提交

# 2. 预检并推送 master + tag 到 GitHub（之后全部交给 Actions）
npm run release

# 只预览发布计划不实际推送：
npm run release:dry
# 重发已有版本（强制更新远端 tag，触发 Release 重跑）：
npm run release -- --force
```

`npm run release` 只做本地三件事：预检（master 分支、工作区干净、package.json / Cargo.toml / CHANGELOG 版本一致）→ 推送 `master` 到 GitHub → 创建并推送 `v*` tag。后续流水线自动衔接：

| 工作流 | 触发 | 作用 |
|---|---|---|
| `CI`（ci.yml） | 推送到 master / PR | 版本漂移门禁、tsc、ESLint、Vitest、Rust fmt/clippy/test |
| `Sync to Gitee`（sync-gitee.yml） | CI 在 master 成功后（或手动触发） | 强制同步 `master` 与 `v*` 标签到 Gitee 镜像仓库 |
| `Release`（release.yml） | 推送 `v*` tag（或手动触发并填 tag） | 构建 NSIS 安装包 + 便携 EXE + SHA256 侧车 → GitHub Release → 同步 Gitee Release（幂等，可重跑） |

**手动补发 / 重跑**：在 Actions 页选择 `Release` → Run workflow 填入已存在的 tag（如 `v1.24.1`），或执行 `gh workflow run release.yml -f tag=v1.24.1`。发布说明统一取自 `CHANGELOG.md` 对应版本条目，GitHub 与 Gitee 共用同一份。

**前置配置**

- GitHub 仓库 Secrets 配置 `GITEE_TOKEN`（Gitee 私人令牌，权限勾选 `projects`）；未配置时 Gitee 同步步骤会告警跳过。
- Gitee 仓库需允许推送：若开启了「从 GitHub 定时拉取镜像」，该仓库为只读，Actions 推送会失败；请关闭定时拉取，改由 `Sync to Gitee` 工作流同步。
- 本地 git 远端约定：`origin` 指向 GitHub（主仓库），`gitee` 指向 Gitee 镜像。

发布完成后用户端启动时自动检测并提示更新（客户端下载的安装包与 `.sha256` 均来自 Gitee Release）。

---

## 常见问题

**Q: 启动时白屏？**
A: 检查 WebView2 Runtime 是否安装（Win11 自带，Win10 需手动安装）；确认 `npm install` 已执行。

**Q: 数据库文件在哪？**
A: `%APPDATA%\com.medicine.system\medicine_system.db`。删除后重启应用会自动重建表结构与种子数据。

**Q: 如何重置数据？**
A: 删除数据库文件后重启，或在 Settings 页面还原早期备份。应用启动时会检测备份是否超过 7 天并提醒。

**Q: 打印无响应？**
A: 确保系统已安装打印机驱动，Tauri 使用系统打印对话框。

**Q: 自动更新失败？**
A: 检查网络、确认 Gitee Release 已发布且包含 `.exe` 安装包与 `.sha256` 校验文件，或手动下载覆盖安装。

**Q: Windows SmartScreen 提示「未知发布者」？**
A: 因未购买代码签名证书，首次安装时会提示。点击「仍要运行」即可。后续考虑购买 OV/EV 证书消除警告（见 [issue IK3Y7P](https://gitee.com/flyxjin/doctor/issues/IK3Y7P)）。

**Q: 没有后端也想看界面？**
A: `npm run dev` 后用普通浏览器打开 <http://localhost:1420> 即进入演示模式（内置拟真数据，仅内存不落盘）；Tauri 窗口内不受影响。

---

## 版本历史

详见 [CHANGELOG.md](CHANGELOG.md)。

- **v1.24.0**（2026-12-18）：软著登记版本定稿 — 配伍禁忌/过敏强制二次复核确认（后端兜底 + 审计日志）、删除处方作废关联收款并保留作废记录、自动备份改为每 6 小时检查且失败界面提示、批量导入遇错整体回滚并按批次键去重；版本号四面统一，文档补齐 PIPL 提示与著作权人署名说明
- **v1.23.0**（2026-11-28）：收款弹窗组件化（PaymentModal + MoneyInput）+ 金额解析前后端语义对齐 + UTC 时间口径过滤 helper 收敛
- **v1.22.0**（2026-11-28）：IPC 三方对账契约（lib.rs ↔ 前端 ↔ mock）+ 演示模式行为对齐（帖数/金额/库存校验/配伍全量 54 对）
- **v1.21.0**（2026-11-28）：查询键工厂 queryKeys.ts（30 处内联缓存键收敛 + golden 测试）+ 批量导入漏失效修复
- **v1.20.0**（2026-11-28）：库存账本模块（流水唯一写入 + FEFO 扣减唯一应用 + 防漏守卫测试）
- **v1.19.0**（2026-11-28）：高风险命令薄壳化 + 18 处模拟测试清零 + 侧栏菜单接入未保存拦截（修复静默丢处方）
- **v1.18.0**（2026-11-20）：**金额全链路整数分**（迁移 018 重建 6 表 8 金额列，不可逆升级）
- **v1.17.x**（2026-11-20）：收款与日结完善 + 版本号同步覆盖 lockfile + 文档对齐
- **v1.16.0**（2026-11-05）：commands.rs 按业务域拆分 + 缓存失效集中化 + 日结半开区间边界统一 + 演示模式契约测试
- **v1.15.0**（2026-11-01）：协议变更 **MIT → AGPL-3.0** + 收款冲正语义
- **v1.14.0**（2026-10-30）：应用锁（PIN + 恢复码）+ 备份 DPAPI 加密（默认开启）+ 每日启动自动备份
- **v1.13.0**（2026-10-27）：时区口径统一（业务日期本地墙上时间 / 审计时间戳 UTC，修复 16:00 后错账）+ 备份还原顺序修复（Windows 文件句柄）
- **v1.12.x**（2026-10）：安装/更新免管理员权限（currentUser）+ 旧版残留检测引导 + NSIS 安装钩子（文件锁/自定义目录）
- **v1.11.0**（2026-10-05）：诊所抬头打印 + 复诊一键复用 + 「我的方剂」个人模板 + 拼音码搜药 + 医师开方量 TOP20 + 效期预警天数可配 + 窗口状态记忆
- **v1.10.0**（2026-10-05）：处方帖数（剂数）+ 煎服法 + 库存页单价行内编辑 + 按分类批量调价
- **v1.4.0**（2026-09-24）：**数据正确性修复 + 安全加固 + UI/商业功能完善** — 删除处方双重回扣库存修复、时区口径统一、更新包 SHA256 校验 + 下载源白名单 + 安装路径校验、未保存处方拦截、备份提醒、帮助/关于弹窗、浏览器演示模式、深色模式对比度修复、CI 工作流修复（详见 [CHANGELOG.md](CHANGELOG.md)）
- **v1.3.0**（2026-08-06）：性能调优 + 全局快捷键 + 主题切换 + 方剂模板扩充 + 数据导入导出统一入口
- **v1.2.0**（2026-08-02）：健壮性增强 + 错误 UI 完善
- **v1.1.0**（2026-07-28）：处方 PDF 导出功能 + GitHub Actions CI/Release 工作流
- **v1.0.0**（2026-07-28）：**里程碑版本** — 功能完成度达到 1.0 标准，定位为生产主推版本；Python 版同步进入维护模式。详见 [docs/ROADMAP.md](docs/ROADMAP.md)
- **v0.3.16**（2026-07-28）：新增用户操作手册（软著申请材料）
- **v0.3.15**（2026-07-25）：代码卫生改进（死代码清理 + 类型逃逸收窄 + 测试补强）
- **v0.3.14**（2026-07-25）：代码质量改进（brooks-lint 修复）
- **v0.3.13**（2026-07-25）：今日概览横幅 + 三页 CSV 导出
- **v0.3.12**（2026-07-25）：患者过敏史预警 + 默认剂量解析 + 查询错误重试 + staleTime 分级缓存
- **v0.3.11**（2026-07-25）：销售趋势可视化 + 库存状态高亮 + 处方库存预警 + 患者复诊复制
- **v0.3.10**（2026-07-25）：Dashboard 增强 + 药材详情 + 备份删除 + 库存导出
- **v0.3.9**（2026-07-25）：6 个处方 Bug 修复 + 侧边栏折叠 + 菜单分组
- **v0.3.8**（2026-07-23）：处方复制/再来一剂
- **v0.3.7**（2026-07-23）：跨批次处方删除回扣 Bug 修复 + 7 项其他改进
- **v0.3.6**（2026-07-23）：桌面图标重新设计
- **v0.3.5**（2026-07-23）：批次 + 效期管理 + FEFO 出库
- **v0.3.4**（2026-07-23）：药材库扩充至 400 味
- **v0.3.3**（2026-07-23）：桌面图标 + formatError + 出库预校验
- **v0.3.2**（2026-07-23）：无感自动更新
- **v0.3.1**（2026-07-22）：价格单位修复
- **v0.3.0**（2026-07-22）：库存变更历史 + 操作日志 + 后端日期筛选 + 事务原子化 + WAL 模式
- **v0.2.0**（2026-07-21）：319 味药材 + 32 张方剂模板 + 患者档案 + 批量导入 + 备份还原
- **v0.1.0**（2026-07-20）：初始版本

---

## License

[GNU AGPL-3.0](LICENSE) — Copyright (c) 2026 东方本草（品牌署名；软著申请表的著作权人按申请人身份证姓名或营业执照名称填写）

自 v1.15.0 起本项目采用 **GNU Affero 通用公共许可证 v3.0（AGPL-3.0-or-later）**：
- 诊所/个人可**免费使用、学习和修改**本软件（含网络交互使用，见 AGPL 第 13 条）；
- 基于**本代码的衍生版本（含二次开发的分发与线上服务）必须同样以 AGPL-3.0 开源**——防止他人闭源打包售卖；
- 著作权人保留**双重授权**能力：需要闭源商业授权（OEM、定制集成、豁免开源义务）请联系作者单独洽谈；
- v1.14.0 及更早历史版本按其发布时的 MIT 协议授权，不受本次变更追溯影响。
