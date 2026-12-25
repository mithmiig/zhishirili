# 凡日历

一款轻量的 Windows 桌面日历小工具：接管任务栏时钟，点击右下角时间即可弹出月历、农历节气、法定节假日、黄历、实时天气，并支持**待办提醒**。

**Windows 10 / 11 x64 · Rust · 无广告 · 无账号 · 无统计 · MIT 开源**

> 本项目 fork 自 [Mad-hu/zhishi-calendar](https://github.com/Mad-hu/zhishi-calendar)（知时日历，MIT 协议），由 [mithmiig](https://github.com/mithmiig) 改造为「凡日历」。感谢原作者的开源贡献；界面风格与图标沿用原作。

<p align="center">
  <img src="docs/screenshots/main.png" width="360" alt="主面板（图示为改造前界面）">
</p>

## 凡日历新增功能

在知时日历的基础上，本版本新增 / 修改：

- **待办与到点提醒**：
  - 有待办的日期在月历格显示圆点角标；
  - 单击选中日期后，黄历卡片下方直接展示当天待办（勾选完成 / 删除）；
  - 双击日期弹出当天待办编辑窗，支持输入内容并选择提醒时刻（±1时 / ±10分钟步进）；
  - 标题栏「待办」入口打开总览页（今日 / 本周 / 全部 / 已完成）；
  - 到达设定时间后弹出置顶提醒面板（完成 / 稍后 10 分钟），数据保存在 `%APPDATA%\ZhishiCalendar\todos.json`。
- **任务栏时钟两行显示**（仅 Windows 10 深色任务栏）：
  - 第一行：时间（精确到秒）+ 周几 + 节日（含圣诞节等公历/农历节日与节气）；
  - 第二行：阳历年月日 + 农历月日；
  - 时钟 DLL 内置 tyme4rs 农历计算，不依赖主程序运行。
- **节假日双数据源**：原作者数据优先，若缺失或未覆盖下一年，自动回退 [NateScarlet/holiday-cn](https://github.com/NateScarlet/holiday-cn)（CI 每日抓取国务院公告），内置数据兜底。
- **和风天气接入**：设置页可选 Open-Meteo / 和风天气双源；支持账号专属 API Host + Key（`X-QW-Api-Key` 鉴权、gzip 自动解压）。
- **主面板常驻指标**：湿度 + 花粉过敏指数（和风生活指数 type=7，等级 1–5 中文文案）。过敏指数独立于天气源：即使天气选 Open-Meteo，只要配置了和风凭据即可显示。
- **托盘图标默认隐藏**：日常操作全部走任务栏时钟（左键弹出 / 右键菜单）；可在「设置 → 常规设置 → 显示托盘图标」找回。
- **品牌与更新**：改名「凡日历」；启动时不再自动检查更新（避免被上游版本覆盖），更新源指向本 fork。

## 继承功能（知时日历原有）

- **月历**：公历 / 农历对照、二十四节气、法定节假日「休 / 班」角标、年月快速选择。
- **黄历**：宜忌、值神、冲煞、纳音、胎神、星宿、彭祖百忌等。
- **天气**：实况 + 逐时 / 7 天预报；自动定位或指定城市搜索；本地缓存离线可看。
- **深色模式**：自动 / 浅色 / 深色，跟随 Windows 实时切换。
- **布局**：自动 / 竖版 / 左右三档，屏幕高度不足时自动切左右布局。
- **设置与自启**：开机自动启动（默认开启，可关闭）；单实例常驻。

## 使用说明

| 操作 | 说明 |
| --- | --- |
| 左键任务栏时间 | 弹出或收起日历面板 |
| 右键任务栏时间 | 显示日历 / 设置… / 退出 |
| 单击日期格 | 选中该日；有待办时黄历下方显示待办列表 |
| **双击日期格** | 弹出该日待办编辑窗（可输入内容、选择提醒时刻） |
| 标题栏「待办」 | 打开待办总览（今日 / 本周 / 全部 / 已完成） |
| 待办输入框 | 支持「9:30 买菜」式前缀时刻，或用下方按钮步进调整 |
| 鼠标悬停天气区域 | 展开天气卡片；点击「查看详情」打开天气弹窗 |
| 设置 → 天气数据源 | 选择 Open-Meteo / 和风，填写和风 Host 与 Key（仅存本机） |
| 设置 → 显示托盘图标 | 默认关闭；打开后托盘图标恢复显示 |
| `←` / `→` / `↑` / `↓` | 切换月份 / 按周切换选中日期 |
| `T` | 回到今天 |
| `Esc` | 关闭弹窗 / 设置 / 选择器 |

## 数据来源与隐私

| 数据 | 来源 | 说明 |
| --- | --- | --- |
| 天气（可选源一） | [Open-Meteo](https://open-meteo.com/)（主）/ [wttr.in](https://wttr.in/)（备） | 免注册，无 API Key |
| 天气（可选源二） | [和风天气](https://dev.qweather.com/) | 需自备账号专属 Host 与 Key；**凭据仅保存在本机 config.json，不提交到仓库** |
| 花粉过敏指数 | 和风天气生活指数 `/v7/indices/1d?type=7` | 独立于天气源；未配置和风时显示「—」 |
| 城市搜索 | Open-Meteo Geocoding API | 仅发送输入的关键字 |
| 自动定位 | [ipwho.is](https://ipwho.is/)（备用 [myip.ipip.net](https://myip.ipip.net/)） | IP 归属地估算，不读取系统定位权限 |
| 农历 / 节气 / 黄历 | [tyme4rs](https://crates.io/crates/tyme4rs) 1.5 | 本地计算 |
| 法定节假日 | 原作者 `data/holidays.json` 优先，[holiday-cn](https://github.com/NateScarlet/holiday-cn) 兜底 | 内置数据 + 本地缓存 + 在线更新三层，离线可用 |
| 软件更新 | 本 fork 的 GitHub Releases | **启动自动检查已关闭**，仅保留设置 → 关于的手动入口 |

- 配置与待办保存在 `%APPDATA%\ZhishiCalendar\`（`config.json`、`todos.json`）；缓存位于 `%LOCALAPPDATA%\ZhishiCalendar\`。
- 不含广告、统计 SDK、埋点或账号系统。

## 从源码构建

环境要求：Rust 1.100+（MSVC 工具链，edition 2024）与 Visual Studio Build Tools（C++ 生成工具）。项目已通过 `.cargo/config.toml` 启用静态 CRT，产物不依赖 VC++ 运行库。

```powershell
# 1. 构建任务栏时钟模块（生成 zhishi_clock.dll）
cd zhishi-clock
cargo build --release

# 2. 构建主程序（生成 zhishi-calendar.exe）
cd ..\zhishi-calendar
cargo build --release

# 3. 把两个产物放到同一目录后运行
```

### 测试与打包

```powershell
# 单元测试（日历 / 天气解析 / 节假日转换 / 待办逻辑等）
cd zhishi-calendar
cargo test --locked

# 离屏渲染冒烟测试（24 个界面状态，不启动时钟、不联网）
cd ..
python tools\smoke.py

# 打包：zip + SHA256SUMS.txt + update.json + Inno Setup 安装包
python tools\package.py            # 无 Inno Setup 时加 --no-installer 只打 zip
```

### 调试环境变量

| 变量 | 作用 |
| --- | --- |
| `ZHISHI_SHOW=1` | 启动后立即显示面板（默认静默） |
| `ZHISHI_MOCK=1` | 使用固定天气数据，便于离线调试 |
| `ZHISHI_DATA=<dir>` | 改用指定目录保存配置与缓存（测试隔离） |
| `ZHISHI_STATE=todos\|todos_ov\|remind\|settings\|...` | 离屏截图状态（待办弹窗 / 总览 / 到点提醒等） |
| `ZHISHI_QW=1` | 截图时模拟已配置和风数据源 |
| `ZHISHI_CAPTURE=out.bmp` | 离屏渲染单帧到 BMP 后退出 |
| `ZHISHI_NO_UPDATE=1` / `ZHISHI_NO_HOLIDAY=1` | 跳过更新检查 / 节假日拉取（测试用） |

## 已知限制

- **任务栏两行时钟仅在 Windows 10 + 深色任务栏生效**（Win11 为 XAML 任务栏，保留系统原生外观；Win10 浅色任务栏同样交回系统绘制）。
- 时钟加宽属于系统级窗口调整，任务栏重建 / 分辨率变化后程序会自动纠偏，如遇异常重新打开程序即可。
- 花粉过敏指数需要和风账号具备天气指数权限（按量计费档每月含 5 万次免费额度）。
- holiday-cn 的年份按国务院文件标题归属，程序已同时拉取当年与次年两份文件规避跨年问题。
- 暂未做代码签名，首次运行可能触发 SmartScreen，选择「更多信息 → 仍要运行」即可。

## 致谢与许可

- 基座项目：[知时日历 Mad-hu/zhishi-calendar](https://github.com/Mad-hu/zhishi-calendar)，[MIT License](LICENSE) © 2026 Mad-hu。图标与界面设计为原作者原创，本 fork 沿用未改；原作者的赞助二维码保留在 [docs/](docs/) 目录，如需支持原作者可前往原仓库。
- 节假日兜底数据：[NateScarlet/holiday-cn](https://github.com/NateScarlet/holiday-cn)（MIT）。
- 农历计算：[tyme4rs](https://crates.io/crates/tyme4rs)；天气：[Open-Meteo](https://open-meteo.com/)、[和风天气](https://dev.qweather.com/)。
- 第三方依赖许可证清单见 [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)。

本 fork 为个人使用改造的项目，不承接商业定制；使用中遇到问题欢迎在本仓库提 Issue。
