# BatteryHub（任务栏无线设备电量）— 本仓库说明

本仓库是 **ferloom / Wireless-Device-Battery-Monitor**（BatteryHub 2.2，Rust 重写版）的 fork。

- 原作者：**ferloom** — https://github.com/ferloom/Wireless-Device-Battery-Monitor
- 原始项目及其全部代码、界面、文档版权归原作者所有
- 许可证：**GPL-3.0**（见 [LICENSE](LICENSE)），本 fork 同样以 GPL-3.0 发布

本仓库的代码基线是上游发布的 **v2.2.0**（`VERSION` 文件亦为 2.2.0），未并入上游之后的版本（v2.3.x）改动；
所以与上游当前 `main` 相比，会缺少它后来新增的几个驱动与功能，属预期行为，不是删代码。

本 fork 只在原项目基础上补充了三款设备的电量读取驱动，没有改动原有的任务栏贴片渲染、悬停卡片、设置界面等交互逻辑。

## 本 fork 的改动

1. `src/drivers/mchose_r9.rs`（新增）— 迈从 R9 耳机（2.4G dongle，`3837:6013`）。
   原版走 HID 标准电量页读不到该耳机，改为在 HID 集合 `FF07:0222` 上发送 64 字节请求
   （`55 AA 01 00 01 00 01 0B` 后续补零），从响应的 `r[9]` 取电量百分比，精度 1%。
2. `src/drivers/gamesir_nova.rs`（新增）— 盖世小鸡 启明星2 手柄（`045E:02E0`，Xbox 兼容 HID）。
   Windows.Gaming.Input 对此设备返回合成报告（固定 10%），因此改走 BLE GATT 电池服务
   `0x180F` / `0x2A19` 读真实电量；同时记住上次连通地址、放宽扫描窗口（5 s），
   避免手柄在经典 HID 通道忙时停止广播导致偶发读不到。
3. `src/ble.rs` — 增加 BLE 广播缓存（`Advert` / `advert_map` / `find_advert` / `find_adverts` /
   `remember_advert`，保留 60 s，最多 128 条），用于匹配没有广播名称的设备。
4. `src/device.rs` — 在 bluecaster 之后接入 `gamesir_nova::poll`。
5. `src/drivers/mod.rs` — 注册上述两个新驱动模块。
6. `build.rs` — 增加 `BH_SKIP_RES` 环境变量开关，用于在缺少 `windres` 的环境里跳过资源嵌入
   （默认不设置时行为与上游完全一致）。

## 构建

步骤与上游 README 相同，本 fork 未引入新的第三方依赖。Windows 下建议使用 MSVC 工具链；
若在 gnu 工具链且无 `windres` 的环境里构建，可设 `BH_SKIP_RES=1` 跳过图标/manifest 嵌入，
构建出的 exe 不带图标（功能不受影响），需要时再用 `rcedit` 补注入 `res\app.manifest`
与 `res\batteryhub.ico`——注意 `app.manifest` 里的 Windows 10 兼容声明与 PerMonitorV2
是任务栏贴片窗口能创建的前提。

## 已知限制

- R9 是 1% 精度读数，会在相邻数值间跳动，属正常。
- 手柄电量经 BLE 读取，需要手柄处于开机且可被扫描的状态；若同时被经典 HID 独占，可能延迟数十秒才出数。
- 其余设备支持范围、参数说明请以上游 README 为准。

## 致谢

界面、架构、设备框架均来自原作者 ferloom 的项目，本 fork 仅做少量驱动层扩展。
如上游合并这些驱动，建议直接使用上游版本。
