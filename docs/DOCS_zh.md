# 开发文档

本文面向开发与维护。用户向说明见 [README.md](../README.md)。

---

## 目录

1. [概述](#1-概述)
2. [开发 / 构建 / 发布](#2-开发--构建--发布)
3. [目录结构](#3-目录结构)
4. [架构与模块](#4-架构与模块)
5. [跨平台差异](#5-跨平台差异)
6. [国际化（i18n）](#6-国际化i18n)
7. [附录：格式支持与许可](#7-附录格式支持与许可)
8. [附录：文字检测器导出](#8-附录文字检测器导出)
9. [附录：与 Saber-Translator 的差异](#9-附录与-saber-translator-的差异)

---

## 1. 概述

SuperManGa 是 **Vue 3 + Tauri 2** 的桌面应用：一次打开一个文件夹、压缩包或电子书，按条漫纵向滚动，或单页 / 双页翻页；可选神经网络超分、翻译（文字检测 → OCR → 在线翻译）。

| 层 | 技术 |
|---|---|
| 前端 | Vue 3、Vite、TypeScript、vue-i18n |
| 桌面壳 | Tauri 2、Rust |
| 原生依赖 | pdfium（按平台拉取）、ONNX Runtime（按需下载）、UnRAR（RAR/CBR） |

图片通过自定义协议按页返回（Windows / Android：`http://comic.localhost`；其他平台：`comic://localhost`）。超分结果同理走 `neural` 协议；书籍目录封面 / 类型图标走 `cover` 协议（同上，Win/Android 为 `http://cover.localhost`）。

文件关联、右键菜单、WebView2 检测、Windows Media OCR 等为 Windows 专用能力。主实例互斥在各桌面平台均有。

---

## 2. 开发 / 构建 / 发布

### 2.1 前置条件

| 依赖 | 说明 |
|---|---|
| **Node.js** | 版本见仓库根目录 [`.node-version`](../.node-version)（当前为 `22.22.2`） |
| **Rust** | stable 工具链；与 Tauri 2 兼容 |
| **Windows** | Visual Studio **C++ 生成工具**；**WebView2** Evergreen（Win10/11 通常已带；启动前会检测，缺失则原生提示并打开微软下载页）。打 NSIS 安装包时还需本机 NSIS（Tauri CLI 首次打包会下载） |
| **Linux** | `webkit2gtk-4.1` 及构建依赖（见 CI：`libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf` 等） |
| **macOS** | Xcode CLT；使用系统 WKWebView |

### 2.2 本地开发

```bash
npm install
npm run fetch:pdfium   # 下载本机平台 pdfium（Win: pdfium.dll / macOS: libpdfium.dylib / Linux: libpdfium.so）
npm run dev
```

- `npm run dev` 会先跑 `predev`（`fetch-pdfium.mjs --optional`），拉取失败不阻断。
- 加密 PDF / PDF 栅格化依赖 pdfium；发版时 `beforeBuildCommand` 与 CI 会按目标平台拉取并打进包。安装包 / 便携包只带对应平台的库文件（Windows：`pdfium.dll`；macOS：`libpdfium.dylib`；Linux：`libpdfium.so`），不带 `README.md` 和 `.pdfium-stamp`。Windows 安装版与便携版都把 `pdfium.dll` 放在 exe 同级；macOS 放在 `SuperManGa.app/Contents/Resources/`；Linux deb 放在 `/usr/lib/SuperManGa/`。
- 开发服务器默认 `http://localhost:1420`（见 `tauri.conf.json` 的 `devUrl`）。

**可选 UI 演示（仅会话内，不持久化设置）：**

```
http://localhost:1420/?demo=1
```

用程序生成的 24 页演示界面与阅读交互。设置/历史仍只由桌面端 `reader.json` / `history.json` 持久化；纯浏览器下无后端存储。

### 2.3 本机构建与 Windows 产物

```bash
npm run build         # 各平台：tauri build --no-bundle（不打安装包）
npm run build:win     # Windows：NSIS 安装包 + portable zip
npm run build:mac     # macOS：打 dmg（交叉编译可加 -- --target …）
npm run build:linux   # Linux：打 deb
```

| 命令 | 作用 |
|---|---|
| `build` | 编译前端 + Rust，`--no-bundle`，**跨平台可用** |
| `build:win` | 仅 Windows：`tauri build --bundles nsis`，再打 portable zip，并把安装包改名为 `SuperManGa-*-windows-x64-setup.exe` |
| `build:mac` | 仅 macOS：`tauri build --bundles dmg` |
| `build:linux` | 仅 Linux：`tauri build --bundles deb` |

Windows 产物：

```
src-tauri/target/release/bundle/nsis/SuperManGa-*-windows-x64-setup.exe
src-tauri/target/release/bundle/portable/SuperManGa-*-windows-x64.zip
└── SuperManGa-*-windows-x64
    ├── SuperManGa.exe
    └── pdfium.dll
```

**Windows 便携版：** 首次运行在 exe 同级创建 `SuperManGaData/`（不可写则回退系统应用数据目录）。

**Windows 安装版 / macOS / Linux：** 默认写在系统应用数据目录下的 `SuperManGaData/`（不写在安装目录或 `.app` 内，避免升级时丢数据）。安装版以 exe 同级是否存在 `uninstall.exe` 识别。

### 2.4 GitHub Actions 发版

工作流：[`.github/workflows/release.yml`](../.github/workflows/release.yml)

1. 用 npm 升版本（会改 `package.json`，并经 `version` 钩子同步 `Cargo.toml`、`tauri.conf.json` 和 README 下载链接，再提交并打 `v*` tag）：

   ```bash
   npm version patch   # 或 minor / major
   git push origin HEAD --follow-tags
   ```

   若只改了 `package.json`、尚未打 tag：`npm run sync-version`。

2. 推送 `v*` tag 时，CI 校验 tag 与三处版本一致，再分别构建并上传产物：

| 平台 | 产物 | 最低系统版本 |
|---|---|---|
| Windows x64 | `SuperManGa-*-windows-x64-setup.exe`（安装包）、`SuperManGa-*-windows-x64.zip`（便携版） | Windows 10+ |
| macOS arm64 | `SuperManGa-*-macos-arm64.dmg` | macOS 11+ |
| macOS x64 | `SuperManGa-*-macos-x64.dmg` | macOS 10.15+ |
| Linux arm64 | `SuperManGa-*-linux-arm64.deb` | Ubuntu 22.04+ / Debian 12+ |
| Linux x64 | `SuperManGa-*-linux-x64.deb` | Ubuntu 22.04+ / Debian 12+ |

也可在 Actions 里 `workflow_dispatch` 手动跑 **Release**，只拿构建产物、不发 GitHub Release。

### 2.5 macOS 安装与使用

当前发版未使用 Apple Developer ID 签名与公证，启动时可能会被 Gatekeeper 拦截（「无法验证开发者」）。

`tauri.conf.json` 里 `bundle.macOS.signingIdentity` 为 `"-"`（ad-hoc），`hardenedRuntime` 为 `false`，CI 也不做 notarize。下载的 `.dmg` / `.app` 会带 `com.apple.quarantine`。

**用户侧临时处理：**

1. 打开 **系统设置 → 隐私与安全性**，滑到下方点 **仍要打开**（再确认一次）。
2. 或对 `.app` **右键 → 打开**（比直接双击更容易放行）。
3. 或去掉隔离标记后再开：`xattr -dr com.apple.quarantine /Applications/SuperManGa.app`（路径按实际安装位置改）。

**彻底解决（维护者）：**

加入 [Apple Developer Program](https://developer.apple.com/programs/)，用 **Developer ID Application** 证书签名，打开 `hardenedRuntime`，并对 `.app` / `.dmg` 做 **notarize + staple**；在 CI 配置相应证书与 `APPLE_ID` / 团队 ID / app-specific password（或 API key）密钥。

未完成前，文档与 FAQ 需说明上述临时步骤。

### 2.6 Linux 安装与使用

`.deb` 在 Ubuntu 22.04（glibc **2.35**）上构建，以便跑在 Debian 12 / Ubuntu 22.04+。

在 `.deb` 所在目录执行（`./` 不可省略）：

```bash
# x64
sudo apt install ./SuperManGa-*-linux-x64.deb

# arm64
sudo apt install ./SuperManGa-*-linux-arm64.deb
```

或：`sudo dpkg -i SuperManGa-*-linux-*.deb`，缺依赖时再 `sudo apt-get install -f`。装好后应用菜单可启动，或运行 `supermanga`。

### 2.7 ONNX 运行时与模型

用 [`tools/pack-data/`](../tools/pack-data/) 打包运行时与模型，会输出一堆 `{stem}-v{ver}.zip` 和一个清单文件 `manifest.json`，统一放在 GitHub Release tag **`data`**。

下载到本机目录为：

```
数据目录/SuperManGaData/data/
├── {stem}-v{ver}/
└── manifest.json
```

清单条目为 `{ version, bytes, sha256 }`：
- `version`：资源版本
- `bytes`：供界面显示下载大小
- `sha256`：在下载后校验坏包

应用内置 seed 清单，设置 → 通用 →「启动时获取最新资源清单」（`fetchDataManifestOnStartup`，默认开）：
- 开启：会在应用启动后，在后台短超时静默获取
- 关闭：可手动拉取

运行时选型（按平台下载，stem 形如 `runtime-{os}-{arch}-{flavor}`，例如 `runtime-macos-arm64-cpu`）：

| 本机条件 | 行为 |
|---|---|
| 有匹配本机的 `runtime-*-cuda*-v…` | 选用 CUDA ORT，可用则走 GPU EP |
| 无 CUDA / 无 GPU 包，但有本机 `runtime-*-cpu-v…` | 自动选用 CPU，显示已就绪 |
| 只有 CUDA 包、没有本机 CPU 包 | 显示「初始化」，需下载 CPU 包 |

- ORT CUDA 包仅 Windows/Linux x64
- macOS 用同一套 CPU 包，推理时自动挂 **CoreML** EP（Apple GPU / Neural Engine）
- macOS Intel（x64）使用官方最后一版预编译 **ORT 1.23.0**（`runtime-macos-x64-cpu`），其余平台为 1.30。
- ONNX 模型包不分平台

### 2.8 离线数据包

程序包和数据包分开。数据包不更新时，发新版本只发程序。

`SuperManGaData.zip` 装进全部系统的 ONNX 运行时和全部模型。解压后得到 `SuperManGaData/data/…`，当前系统用不到的运行时可以自行删掉。

```bash
# 可选：本地先打好各包
cd tools/pack-data && python pack.py && cd ../..

npm run bundle:data
# 产出：
#   tools/pack-data/data/SuperManGaData.zip
```

结构：

```
SuperManGaData.zip
└── SuperManGaData/
    └── data/
        ├── manifest.json
        ├── runtime-*
        ├── neural-*
        ├── detector-*
        ├── ocr-*
        └── …
```

zip 里已经带 `SuperManGaData/` 这一层，解压到数据目录的上一级：

- Windows 便携版：exe 同级
- Windows 安装版：`%APPDATA%\dev.ssnangua.supermanga\`
- macOS：`~/Library/Application Support/dev.ssnangua.supermanga/`
- Linux：`~/.local/share/dev.ssnangua.supermanga/`

已有 `tools/pack-data/data/{pack}.zip`（及同目录 `manifest.json`）时不从 GitHub 下该包；缺的才回退 Release tag `data`。

`SuperManGaData.zip` 放网盘，不放 GitHub Releases。应用内按单个包下载的 zip 和 `manifest.json` 仍在 Release tag `data`。

---

## 3. 目录结构

```
SuperManGa/
├── package.json              # name: supermanga
├── .node-version
├── index.html / log.html / convert.html  # Vite 多页入口（根目录为 Vite/Tauri 惯例）
├── README.md                 # 中文用户说明（仓库首页）
├── docs/
│   ├── README_en.md / README_ja.md / README_ko.md
│   ├── DOCS_zh.md / DOCS_en.md
│   └── screenshot.jpg
├── public/
│   └── icon.png
├── scripts/
│   ├── fetch-pdfium.mjs
│   ├── pack-portable.mjs
│   ├── pack-installer.mjs
│   ├── bundle-data.mjs
│   └── check-i18n.mjs
├── tools/                    # 离线工具（不打进安装包）
│   ├── pack-data/            # 打 data Release zip + manifest
│   └── export-detectors/     # 文字检测器 → ONNX（供 pack-data）
├── src/                      # Vue 前端
│   ├── main.ts               # 主窗口入口
│   ├── log-main.ts / LogApp.vue
│   ├── App.vue
│   ├── reader.ts             # 对外入口；打开漫画、阅读会话、OCR、快捷键
│   ├── reader/               # 设置、历史、界面状态、阅读视图与会话状态
│   │   ├── types.ts / fits.ts / paths.ts / env.ts / runtime.ts
│   │   ├── settings.ts       # 设置 reactive、持久化、快捷键、主题
│   │   ├── history.ts
│   │   ├── ui.ts             # 对话框、侧栏与全屏浮层状态
│   │   ├── view.ts           # 单本漫画阅读视图
│   │   └── state.ts          # 当前漫画、页码、拆页等会话状态
│   ├── i18n.ts               # 五语言文案
│   ├── components/           # UI（阅读视图、书籍目录视图、设置、OCR/神经资源对话框；共享 App* 控件、页缩略图格子 AppPageThumbGrid 等）
│   ├── composables/
│   ├── assets/
│   └── lib/
│       ├── ocr/              # 检测器/引擎 catalog、可用性、翻译队列
│       ├── render/           # 神经超分、重采样 worker、纹理限制等
│       ├── translation/      # 翻译提供商类型、默认值、字体
│       ├── bookDir.ts        # 书籍目录 list / 封面 URL / 面包屑
│       ├── chapters.ts / chapterRules.ts / bookmarks.ts
│       └── updateCheck.ts
└── src-tauri/
    ├── tauri.conf.json       # productName: SuperManGa
    ├── tauri.windows.conf.json / tauri.macos.conf.json / tauri.linux.conf.json
    ├── Cargo.toml            # package name: supermanga
    ├── capabilities/
    ├── icons/
    ├── windows/hooks.nsh     # NSIS：清理旧版 resources/pdfium 布局
    ├── resources/pdfium/     # fetch 产物（gitignore 常见；打包只取库文件）
    └── src/
        ├── main.rs / lib.rs  # 入口：协议注册、invoke、setup
        ├── commands.rs       # open_path、书签、list_book_dir、系统信息等
        ├── open.rs           # 启动参数 / 打开队列
        ├── protocol.rs       # comic / neural / cover URI scheme 响应
        ├── state.rs
        ├── app_cache.rs      # SuperManGaData 根路径与子目录
        ├── book_dir.rs       # 书籍目录列表、封面 peek/压缩、类型图标
        ├── secrets.rs        # 翻译密钥（keyring + 文件回退）
        ├── instance.rs       # 主实例互斥（Win 互斥 / Unix flock）
        ├── ui_bus.rs         # 阅读器间 UI 总线（IPC 与 data-root.json 同级）
        ├── store_watch.rs    # 用系统文件监视同步 reader.json / data-root.json
        ├── tool_process/     # 全局工具进程（当前 convert；预留书架）
        ├── macos_dock_menu.rs # macOS Dock 右键「打开新窗口」
        ├── windows_jumplist.rs # Windows 任务栏 Jump List「打开新窗口」
        ├── linux/supermanga.desktop # deb Desktop Action「打开新窗口」
        ├── update.rs         # GitHub Releases 检查；Windows 安装版可应用内下载/安装
        ├── association.rs    # 文件关联 / 右键菜单（Windows）
        ├── webview2_check.rs # WebView2 检测（Windows only）
        ├── window_state.rs   # 窗口几何恢复；Windows HWND 图标
        ├── system_fonts.rs
        ├── app_log.rs
        ├── convert/          # 批量转换为 .cbz（打包 + 工具进程入口）
        ├── ocr_assets.rs
        ├── archive/          # 文件夹 / zip / rar / 7z / epub / pdf / mobi
        ├── data_packs.rs / neural_sr/  # data Release 清单、ORT、推理
        ├── ocr/              # 检测器 + 各 OCR 引擎
        └── translation/      # 在线翻译提供商
```

#### 辅助脚本

| 脚本 | 作用 |
|---|---|
| [`scripts/fetch-pdfium.mjs`](../scripts/fetch-pdfium.mjs) | 按本机或 `PDFIUM_TARGET` / `TAURI_ENV_TARGET_TRIPLE` 下载 pdfium 到 `src-tauri/resources/pdfium/`；打包时只把库文件放到资源根目录 |
| [`scripts/pack-portable.mjs`](../scripts/pack-portable.mjs) | 将 `target/release/SuperManGa.exe` 打成 Windows portable zip，并附带 pdfium |
| [`scripts/pack-installer.mjs`](../scripts/pack-installer.mjs) | 将 NSIS 安装包改名为 `SuperManGa-*-windows-x64-setup.exe` |
| [`scripts/bundle-data.mjs`](../scripts/bundle-data.mjs) | 全部运行时 + 模型 → `tools/pack-data/data/SuperManGaData.zip`（优先本地 pack-data，缺的回退 Release tag `data`） |
| [`scripts/check-i18n.mjs`](../scripts/check-i18n.mjs) | 检查 `src/i18n.ts` 各语言键一致，并扫描源码中未声明的 `$t` / `t(` 键 |
| [`scripts/sync-version.mjs`](../scripts/sync-version.mjs) | 把 `package.json` 的 version 同步到 Cargo.toml、Cargo.lock、tauri.conf、README；`npm version` 会自动跑 |
| [`scripts/build-resample-wasm.mjs`](../scripts/build-resample-wasm.mjs) | 编译 `crates/resample-wasm`（`wasm-pack` / `simd128`）到 `src/lib/render/resample_wasm/`；`npm run build:resample-wasm` |
| [`scripts/bench-resample.mts`](../scripts/bench-resample.mts) | JS 重采样核计时；写出 `.bench-out/*.rgba` 供 WASM / native 对照（见 §4.C） |
| [`scripts/bench-resample-wasm.mts`](../scripts/bench-resample-wasm.mts) | 同一张 raw 上对比 WASM vs JS 中位耗时 |
| [`scripts/bench-resample-native`](../scripts/bench-resample-native) | 同算法原生 Rust 计时（对照 IPC 外的内核上限） |

常用 npm scripts：`dev`、`fetch:pdfium`、`build:resample-wasm`、`build:win`、`build:mac`、`build:linux`、`bundle:data`、`sync-version`、`preview`。

---

## 4. 架构与模块

### 4.0 总览

```mermaid
flowchart LR
  UI["Vue UI<br/>App.vue / reader.ts"]
  IPC["Tauri invoke / events"]
  RS["Rust 后端<br/>lib.rs"]
  ARC["archive/"]
  PROT["protocol<br/>comic + neural"]
  NSR["neural_sr/"]
  OCR["ocr/ + translation/"]
  DATA["SuperManGaData"]

  UI --> IPC --> RS
  RS --> ARC
  RS --> PROT
  RS --> NSR
  RS --> OCR
  ARC --> DATA
  NSR --> DATA
  OCR --> DATA
  PROT --> ARC
  PROT --> NSR
  UI -->|"img src"| PROT
```

---

### A) 打开漫画流程

UI 调用 `open_path` → Rust 按扩展名选择 backend → 列出页面 → 必要时后台解压 / 栅格化 → 前端用 `protocol_origin` + 页索引加载图片。解压只写出页面文件；`extract-progress` 约每秒 24 次上报。量尺寸在显示需要时进行：单页 / 双页对当前页和预取邻页调用 `measure_pages`；滚动模式在解压完成后后台 `start_measure` 补全书尺寸，视口附近仍可先按需测量。RAR / CBR / 实体 7z / PDF / 需抽取的 MOBI 在 `comic-cache/` 完整有效时，用清单里的落盘路径和缓存页打开。

```mermaid
sequenceDiagram
  participant UI as Vue reader.ts
  participant CMD as commands::open_path
  participant ARC as archive::open
  participant PROT as comic protocol
  participant CACHE as SuperManGaData/comic-cache

  UI->>CMD: open_path(path, readSubfolder, locale, password?)
  CMD->>ARC: 识别格式并打开
  alt 文件夹 / ZIP / CBZ / EPUB（可流式读）
    ARC-->>CMD: pages + Backend::Files|Zip|…
  else RAR / CBR / 7z / PDF / 部分格式且缓存有效
    ARC->>CACHE: 读 manifest 与缓存页
    ARC-->>CMD: pages + Backend::Files
  else RAR / CBR / 7z / PDF / 部分格式且缓存无效
    ARC->>CACHE: 解压或渲染到缓存
    ARC-->>CMD: pages + extracting=true + CacheBackend
  end
  CMD-->>UI: OpenedComic{sessionId, pages, protocolOrigin, …}
  UI->>PROT: GET …/sessionId/index
  PROT->>ARC: Backend.read(index)
  ARC-->>PROT: image bytes
  PROT-->>UI: image/*

  opt 单页 / 双页：当前页与预取邻页需要尺寸
    UI->>CMD: measure_pages(sessionId, indexes)
    CMD-->>UI: page-metrics 事件（宽高）
  end
  opt 滚动模式且解压已完成：全书尺寸
    UI->>CMD: start_measure(sessionId)
    CMD-->>UI: page-metrics 事件（宽高）
  end
```

**支持打开：** 文件夹；`.zip` / `.cbz`；`.rar` / `.cbr`；实体 `.7z`；`.epub`；`.pdf`；无 DRM 的 `.mobi` / `.azw3` / `.azw`（不支持 KFX）。凡需解压、抽取或栅格化到本地缓存的类型（RAR/CBR、实体 7z、PDF、不能随机读取的 MOBI 等）都走同一套流程：只写出页面文件，解压进度约每秒上报 24 次；已就绪的页可先看。`comic-cache/{书名}-{hash}/` 尽量保留压缩包内相对路径和目录层级（与转 CBZ 同一套落盘规则）；路径不安全或互相覆盖时退回编号名。目录内 `manifest.json` 含 `version`（当前为 `1`）、`complete` 和按页序排列的 `files`；版本对不上、未完成或缺页时视为缓存无效并重新抽取。完整缓存会一直保留，直到在设置里手动清除漫画缓存。

换书 / 关闭时：Rust `open_path` 会 `cancel` 上一会话的 archive backend；前端 `releaseReaderSessionResources()` 清空重采样 LRU、页面源 ImageBitmap、放大镜帧、神经超分队列/内存缓存，并取消 OCR（避免连开多本时 WebView 内存涨到崩溃）。

---

### B) 阅读模式与章节

| 模式 | 说明 |
|---|---|
| `single` | 单页翻页 |
| `double` | 双页；LTR / RTL；适应宽 / 高 / 整页。**首页单独显示**（`isolateCover`）：开启时若当前非双页会一并切到双页 |
| `scroll` | 条漫纵向连续滚动；视口附近挂图；方向键上下按步长滚动。缩略图视图打开时阅读画布会卸下；关掉缩略图且仍停在同一页时，恢复该页内原先的滚动位置。在缩略图里点选另一页，或用快捷键 / 侧栏跳到另一页后再回到阅读，视口顶部与新页顶部对齐 |
| `splitDoublePages` | **切分为两页**：按开页方向把每张图均分为两页，双页模式下会并排拼回 |

播放 / 停止默认快捷键为 `P`。`PageDown` 执行下一页。固定的 `Space` 与鼠标左键点击相同：画面还能滚动时先翻下一屏，否则翻下一页。快捷键列表里 `Space` 对应「下一页 / 下一屏」，且不可修改。

「文件 → 最近打开」列表项悬停时右侧出现「在资源管理器中显示」和关闭按钮。前者在资源管理器中定位该路径并关闭菜单；后者从 `history.json` 移除该条，菜单保持打开。列表宽度按全部文件名计算，窗口变宽时菜单可随之变宽，直到完整显示最长文件名或碰到窗口边缘。悬停出现这两个按钮时，文件名可以被挤出省略号。

阅读模式、切分为两页、首页单独显示，以及当前模式的缩放 / 开页方向 / 固定宽度 / 原图缩放和缩放倍率，连同重采样、亮度 / 对比度 / 饱和度、文字检测器、OCR 引擎和 OCR 源语言，都写在该漫画的 `history.json` 条目 `view` 里。目标语言和翻译服务保存在 `reader.json`，所有漫画共用。重新打开历史中的漫画时先恢复这份 `view`，再按物理页码定位到该条记录的当前页，首屏直接显示这一页；并把其中会写入 `reader.json` 的项同步为该漫画的设置。尚未进入历史的漫画使用 `reader.json` 里对应默认值（即最后打开漫画留下的设置）；切分和首页单独显示默认为关。较早的历史条目若缺少后一组字段，打开时用 `reader.json` 补齐。翻译开关仍只作用于当前会话，关书或换书后关闭。漫画掉出历史条数后，对应阅读偏好一并丢弃。

章节划分（前端 [`src/lib/chapters.ts`](../src/lib/chapters.ts)）：

```mermaid
flowchart TD
  P[页面列表 pages] --> D{唯一父目录数 > 1?}
  D -->|是| F[每个不同子目录 = 一章<br/>标题为相对目录名]
  D -->|否| R[对图片文件名套用设置中的正则规则<br/>默认类似 数字_数字]
  R --> C[首次匹配到的标题开新章]
  F --> BM[书签: 漫画旁同名 .smbookmarks<br/>每行 页码:备注]
  C --> BM
```

书签由 Rust `load_bookmarks` / `save_bookmarks` / `delete_bookmarks` 读写漫画路径旁的 `.smbookmarks` 文件。

---

### B′) 书籍目录（bookDir）

与「书架」功能区分：当前 **bookDir** 是阅读器内的**同级目录浏览**（UI 文案仍称「书籍目录」），不是独立书架宿主。

| 项 | 说明 |
|---|---|
| 入口 | 工具栏按钮 / 快捷键 `D`（`shortcut` id：`bookDir`）；与缩略图互斥 |
| 状态 | `reader/ui.ts`：`bookDirOpen`、`bookDirPath`；`reader.ts`：`bookDirHasCurrent`、`bookDirLocateRequest`、`bookDirCoverPickActive`、`bookDirCoverPickOpening` |
| 前端 | [`BookDirView.vue`](../src/components/BookDirView.vue)、[`lib/bookDir.ts`](../src/lib/bookDir.ts)、页列表 [`AppPageThumbGrid.vue`](../src/components/AppPageThumbGrid.vue) |
| 后端 | [`book_dir.rs`](../src-tauri/src/book_dir.rs)：`list_book_dir`、`peek_book_cover`、`list_book_cover_pages`、`book_cover_pick_needs_extract`、`begin_book_cover_pick`、`peek_book_cover_page`、`set_book_cover_page`、`end_book_cover_pick`、`file_type_icon` |
| 协议 | `cover`（封面 WebP / 原图 peek、选封面原图、扩展名类型图标）；键形如 `covers/…`、`covers/pick/{index}`、`type-icons/…` |

```mermaid
flowchart TD
  TB[工具栏 / 快捷键 D] --> TOG[toggleBookDir]
  TOG --> DIR[bookDirPath = 当前漫画父目录]
  DIR --> LIST[list_book_dir]
  LIST --> GRID[BookDirView 虚拟网格]
  GRID --> PEEK[peek_book_cover]
  PEEK -->|先返回 .src.*| RAW[前端显示原图]
  PEEK --> COMP[后台压 WebP]
  COMP --> EVT[book-dir-cover-ready]
  EVT --> STACK[叠层预加载 WebP 后盖住原图]
  STACK --> DEL[删除磁盘 .src.*]
```

要点：

- **列表**：可打开的压缩包 / 电子书 / 子文件夹；面包屑 + 后退 / 前进 / 上层；右键打开 / 进入 / 选择封面 / 在资源管理器中显示。列表项没有封面图时「选择封面」禁用。
- **选择封面**：不打开阅读会话、不切到缩略图视图；面包屑保留，右侧工具栏仍高亮「书籍目录」。左侧工具按钮改为缩略图视图那一套（显示页码、显示名称、缩略图尺寸），并读写页缩略图的 `thumbShowIndex` / `thumbShowName` / `thumbSize`。选封面没有当前页，因此不显示「定位到当前页」。点击后立刻进入选封面缩略图列表；若该书需要解压/抽取且尚无完整 `comic-cache/`，先显示「正在打开」，抽取完成后再铺页。完整漫画缓存的页列表读 `manifest.json` 里按页序记录的落盘路径。页列表复用 [`AppPageThumbGrid.vue`](../src/components/AppPageThumbGrid.vue) 直接显示该漫画的原图（CSS 缩放到格子）。单击一页后立刻回到目录列表，该格子先显示封面加载中的流光；所选原图在后台压成封面 WebP，落盘后再显示新封面。文件夹页列表跟随 `readSubfolder`。需解压/抽取的类型优先读 `comic-cache/`，没有缓存时复用阅读器抽取逻辑写入漫画缓存再读图。选封面过程不往封面缓存写页图；封面缓存目录里每本漫画只保留一张封面。
- **封面**：列表取封面只抽取一张图，写入 `cover-cache/`；若该书已有完整 `comic-cache/`，直接读第 0 页。列表封面不会把整本解进漫画缓存。打开阅读或选择封面时，才把全书解压/抽取到 `comic-cache/`。先 peek 原图尽快上屏；异步压成 WebP 后发 `book-dir-cover-ready`；前端用原图垫底、WebP 叠层（类似 `PageMedia`），就绪后再删 raw，避免缓存虚胖与换图闪烁。加密包可试密码本（不碰阅读会话）。
- **类型图标**：按扩展名（及文件夹哨兵）缓存到 `type-icon-cache/`；Windows 取壳图标，其它平台尽力或回退。启动后在空闲时对阅读器支持的扩展名 + 文件夹强制重取一次（应对用户改默认打开方式后图标变化）。
- **定位**：打开目录后滚到当前漫画；极简 / 全屏下面包屑与菜单栏同浮层收起 / 弹出（`chromeTop`），避免被顶栏挡住。
- **缩略图尺寸 / 显示名称**：目录列表独立为 `settings.bookDirThumbSize`、`bookDirThumbShowName`（与页缩略图的 `thumbSize` / `thumbShowName` / `thumbShowIndex` 分开保存）。选封面页列表改用页缩略图那一套设置。

---

### C) 图像重采样（经典 / Anime4K）

阅读器的「图像」菜单里，有 **CSS 插值**、**经典重采样**、**Anime4K** 与 **神经网络超分**。经典重采样与 Anime4K 都在前端内存里算完再叠到 canvas 上，**不落盘**。

| 配置档 | 实现 | 说明 |
|---|---|---|
| `nearest` / `bilinear` | `<img>` + CSS `image-rendering` | 无 worker |
| `average` / `averageSharpWeak` / `averageSharpStrong` / `bicubic` / `lanczos` | WASM（`simd128`）经 Web Worker | 传统阅读器风格；锐化档在平均画素后再锐化；邻页预采样 |
| `anime4kWeak` / `anime4kStrong` | WebGL（`Anime4kPresenter`） | 邻页预采样 |
| `neural:…` | Tauri + ONNX | 见下一节 |

```mermaid
flowchart LR
  PM[PageMedia] --> DE[displayEnhance 优先级队列]
  DE --> WA[resample.worker]
  WA --> WASM[resample-wasm<br/>Rust / wasm-bindgen / simd128]
  WASM --> BM[ImageBitmap 内存缓存]
  BM --> CV[canvas overlay]
  PM --> IMG[base img 先显示原图]
  CV --> HIDE[overlay 就绪后藏底图]
```

**管线要点**（[`src/lib/render/`](../src/lib/render/)）：

1. `PageMedia` 量出显示盒（单双页 `fill`；滚动 `contain-top`），经 `displayEnhance` 排队（当前页优先于 next/prev）。经典与 Anime4K 都会在当前页就绪后预采样邻页。
2. Worker 只跑 WASM（[`crates/resample-wasm`](../crates/resample-wasm/)），不回退 JS 核；打包缺 `.wasm` 会直接失败以便暴露。
3. **平均画素**：反复 2× box 金字塔逼近目标，再整数盒终步；锐化档再卷积锐化。**bicubic**：Keys a=−1.0、缩小时按比例拉大支撑（负瓣更强，文字应比 CSS「线性」更利；可能有轻微振铃）。**Lanczos-3**：可分离核，缩小时按比例拉大支撑。注：菜单「线性插补」实为 `<img>` + CSS `image-rendering: auto`，与 WASM 双三次不是同一管线。
4. 为何 WASM 而非 Tauri 原生 Rust：图已在前端 `ImageData` 里；走 invoke 要整幅 RGBA 跨进程拷贝，内核快一点也往往被 IPC 吃掉。神经超分才走 Rust（ONNX + 磁盘缓存）。
5. **体验**：先显示解码原图，重采样完成再盖 overlay；overlay 就绪后藏底图（避免透明图/滚动 `contain-top` 透底叠影）。拖进度条时 warm/卸载会 `cancelDisplayEnhance`，丢掉排队任务（进行中的那一枪 WASM 仍会跑完，结果丢弃）。取消用 per-key generation，避免「取消后又入队」把旧 in-flight 结果误当作成功并写进 LRU。
6. **缓存 / DPI**：key 含 `profile|src|objectFit|dpr|layout|canvasW|canvasH`（含 contain-top 高度，避免占位宽高比与定稿共用同一 key）；取缓存要求尺寸完全一致（禁止拉伸贴图）。Canvas 位图 = 设备像素；CSS 宽高显式设为 `bitmap/dpr`（不用 `inset:0`/`width:100%`），避免布局盒带小数时浏览器再缩放位图。布局边缘用 `round(edge×dpr)` 对齐设备像素。切换阅读模式会清空缓存。滚动条槽依赖全局 `.page-rotate`（`styles.css`），勿只放在 `PageView` 里（否则切到滚动后量错盒子）。

**构建与对照**：

- 前端产物：`npm run build:resample-wasm` → `src/lib/render/resample_wasm/`（需本机 `wasm-pack`、`wasm32-unknown-unknown`）。`tauri build` / Release CI 的 `beforeBuildCommand` 会自动跑；`src/lib/render/resample_wasm/` 可提交以便本地 `vite` 免编，crate 的 `pkg/` / `target/` 仍 gitignore
- JS 参考核仅给 bench：[`scripts/lib/resample-js.ts`](../scripts/lib/resample-js.ts)
- 应用内 `resample.ts` 只保留 `ResampleKind` 与 `imageToImageData`

计时脚本（产物在 `scripts/.bench-out/`，已 gitignore）：

```bash
# 1) JS 核：解码样图 → 多档目标尺寸 → 写 sample.rgba / manga-ish.rgba / js-summary.json
npx tsx scripts/bench-resample.mts [imagePath] [runs=25]

# 2) 先编好 WASM，再对比 WASM vs JS（默认读 .bench-out/sample.rgba → 宽边 1920）
npm run build:resample-wasm
npx tsx scripts/bench-resample-wasm.mts

# 3) 同算法原生 Rust（默认读 sample.rgba，contain 到 1920×1080，30 次）
cargo run --release --manifest-path scripts/bench-resample-native/Cargo.toml -- \
  scripts/.bench-out/sample.rgba [boxW=1920] [boxH=1080] [runs=30]
```

相关：`displayEnhance.ts`、`resample.worker.ts`、`resampleAsync.ts`、`PageMedia.vue`、`PageView.vue` / `ScrollView.vue`。

---

### D) 神经网络超分（Neural SR）

按需下载 ONNX Runtime 与模型包 → `neural_upscale` 推理 → 结果写入 `upscaled-cache/` → 前端通过 `neural` 协议读 WebP 缓存。

```mermaid
sequenceDiagram
  participant UI as Vue neural.ts
  participant RT as neural_sr::runtime / download
  participant INF as neural_sr::infer
  participant RES as upscaled cache
  participant PROT as neural protocol

  UI->>RT: init_neural_runtime / install_image_asset
  RT->>RT: 下载 ORT dylib + 模型到 SuperManGaData
  UI->>INF: neural_upscale(session, page, model, …)
  INF->>INF: ORT 推理
  INF->>RES: 写 WebP 结果
  INF-->>UI: fingerprint / key
  UI->>PROT: GET neural…/key
  PROT->>RES: load_cached_webp
  PROT-->>UI: image/webp
```

相关模块：`neural_sr/{download,runtime,infer,cache,results,models,ort_env,cuda}`；
前端 `lib/render/neural.ts`、`NeuralAssetsDialog`、`NeuralSettingsPanel`。
协议 origin：Windows/Android 为 `http://neural.localhost`，其余为 `neural://localhost`。

---

### E) OCR + 翻译管线

```mermaid
flowchart LR
  IMG[页面图像] --> DET[文字检测器<br/>off / CTD / DBNet / YOLO / SaberYOLO]
  DET --> OCR[OCR 引擎<br/>Windows Media / manga-ocr / Paddle / MIT-48 / EasyOCR]
  OCR --> TR[翻译提供商<br/>微软 / Google / DeepL / AI / 国内云等]
  TR --> OV[前端 OcrOverlay 叠加]
  OCR --> OC[(ocr-cache JSON)]
  TR --> OC
```

- **检测器**（可选辅 YOLO 合并、SaberYOLO OBB 精修）：权重按清单从 Release `data` 下载到 `SuperManGaData/data/`。
- **OCR**：Windows Media OCR 仅 Windows，其余为跨平台通用 ONNX。
- **翻译**：密钥优先 OS keyring，失败则写入 OS app-data 下 `secrets/` 应用绑定加密文件（与 `data-root.json` 同级，不在 SuperManGaData 内）。Windows 凭据库单条上限为 2560 字节，密文超出后改写入该加密文件，并丢弃过期的 keyring 副本，避免重载时把有道应用密钥等字段填回空值。清空当前 AI 服务的 API 密钥会同时删掉该服务保存的密钥，不会在随后写盘或重载时填回。密钥被清空时不会自动拉取模型列表。自动拉取成功后，若当前模型为空或不在返回列表中，会选中列表第一项。切换 AI 服务商时，接口地址、密钥、模型会换成该服务商当前保存的值；该服务商某字段为空时，界面也显示为空。
- **代理**：设置里的代理写入进程级 [`http`](../src-tauri/src/http.rs) 配置；翻译、检查更新、清单/资源下载、pdfium 拉取等 ureq 出口统一经 `agent_for_url`（`127.0.0.1` / `localhost` / `::1` 直连）。
- 前端可开启「全书预翻译」或仅当前页/邻页；全书预翻译/预超分的后台队列均从当前页向两侧辐射（先往后再往前）。结果叠在 `OcrOverlay`。

入口命令：`ocr_translate_page`、`cancel_ocr_translate`、`translate_text_cmd`、`list_ai_models`。

---

### F) 设置与 SuperManGaData 布局

**发布版默认根目录：**  
- Windows 便携版：`<exe 目录>/SuperManGaData`（若不可写则回退 OS app data）  
- Windows 安装版 / macOS / Linux：`<OS app data>/SuperManGaData`  

**调试时** 一律 `<OS app data>/SuperManGaData`。  
自定义路径记录在系统 app data 下的 `data-root.json`（定位器始终在固定 OS 目录）。运行时 IPC 与定位器同级（`ipc/`），不放在可迁移的数据根下。

```
<OS app data>/dev.ssnangua.supermanga/
├── data-root.json       # 可选的自定义 SuperManGaData 路径
├── ipc/                 # 跨进程唤醒文件 / Unix socket（运行时）
└── secrets/             # 翻译 API 密钥文件回退（应用绑定）

SuperManGaData/
├── reader.json          # theme / locale / passwordBook / app / reader / convert / *Window
├── history.json         # 最近打开（高频写盘，独立于 prefs；含每本漫画的阅读 view：模式 / 缩放 / 重采样 / 色彩 / OCR 选项）
├── pdfium/              # 运行时下载的 pdfium（若未打进安装包）
├── data/                # 运行时 / 超分模型 / 检测器 / OCR 等数据包 + manifest.json
├── comic-cache/         # 压缩包解压、电子书抽取、PDF 栅格化（保留相对路径；manifest 带 version）
├── cover-cache/         # 书籍目录封面 peek（WebP；短暂 .src.*）
├── type-icon-cache/     # 书籍目录文件类型 / 文件夹壳图标
├── upscaled-cache/      # 超分图片结果
├── ocr-cache/           # 每页 OCR（+翻译）JSON
└── convert-tmp/         # 批量转换临时目录
```

`app_cache.rs` 提供 `get_cache_dir`、`set_cache_dir`、`migrate_cache_dir` 等。设置 UI 在 `SettingsDialog` 等组件；`reader/settings.ts` 运行时合并为一个 reactive。磁盘上：`theme` / `locale` / `passwordBook` 在最外层；`app` 为更新、代理、翻译服务、系统集成等全局项；`reader` 为阅读行为与阅读界面；`convert` 为转换选项；`readerWindow` / `convertWindow` / `logWindow` 为各窗口几何。`reader.json` 和 `history.json` 的读写都在后端完成。启动时只读取已有文件；文件不存在时用内存默认值，不生成空文件。写入时后端加锁、读取当前文件、合并本次要保存的键并原子写回；`app` 和 `reader` 只合并本次字段。文件不存在时，用这次补丁创建对应文件。其他进程在系统文件监视报告该文件（或 `data-root.json`）变化后重载共享项。`reader.translation` 保存翻译服务、目标语言和文字叠层样式（全局共用），以及 OCR 引擎 / 检测器 / 源语言的默认值（已进入历史的漫画以该条 `view` 为准）；`app.translation` 为密钥与各服务配置等。`ReaderPrefs` 以 `themeBackgroundColors.{dark,light}` 分别保存亮 / 暗主题下的阅读画布背景；运行时 `backgroundColor` 取当前主题对应的那一格。启动时 Rust 把 `theme`、`locale` 与 `themeBackgroundColors` 注入 `window.__SUPERMANGA_BOOT__`。首屏按当前主题取画布色；有保存的 `locale` 时界面直接使用该语言，没有时用系统语言。设置 → 常规可启用共用「密码本」（顶层 `passwordBook`，阅读侧开关 `reader.passwordBookEnabled`，默认开）：打开加密文件时先按列表试密码；`PasswordBookDialog` 可增删条目，清空前有确认。设置里可分别清除封面缓存与类型图标缓存（与漫画缓存等独立）。

共享前端控件（`AppButton` / `AppInput` / `AppSelect` / `AppSuggestInput` / `AppIcon` 等）走 Element 风格 API：`AppButton` 支持 `type` / `plain` / `text` / `link`、`typeOnHover`（默认色，悬停再套 type）、`underline`；危险清空类操作常用 `plain` + `type="warning"` + `typeOnHover`。`AppIcon` 用 CSS 变量 `--icon-size` 定尺寸（父级可覆盖；`size` prop 仅在显式传入时写入变量），raw SVG 经 `normalizeSvg` 去 xml/宽高。按钮焦点环仅 `:focus-visible`（键盘），鼠标点击不留强调边框。

---

### G) 更新检查与 Windows 自更新

```mermaid
sequenceDiagram
  participant Boot as setup / reader boot
  participant INST as instance::claim_primary
  participant UI as updateCheck.ts
  participant API as update::check_app_update
  participant GH as GitHub Releases API

  Boot->>INST: claim_primary_instance()
  Note over INST: Windows: Local\\SuperManGa.PrimaryReader 互斥<br/>Unix: flock(temp/supermanga-primary-reader.lock)
  UI->>UI: is_primary_instance?
  alt 非主实例
    UI-->>UI: 跳过启动时自动检查与自动恢复上次漫画
  else 主实例且开启 checkUpdateOnStartup
    UI->>API: check_app_update(network)
    API->>GH: GET …/repos/ssnangua/SuperManGa/releases/latest
    GH-->>API: tag_name / html_url / assets
    API-->>UI: UpdateCheckResult
    opt 有新版本
      UI->>UI: UpdateAvailableDialog
    end
  end
```

流程对齐 ColorTxt：

- **Windows 安装版**（exe 同级有 `uninstall.exe`）：提示是否下载 → 应用内下载 setup（进度）→ 提示退出并安装。安装器用 `/P /UPDATE /R`；若用户点「稍后」，退出应用时仍会安装（不自动重启）。
- **Windows 便携版 / macOS / Linux**：只通知，并打开 GitHub 下载页。便携版会说明不支持应用内更新。

手动「检查更新」不强制主实例门闩；启动静默检查与「自动打开上次漫画」共用主实例门闩。

---

### H) 工具：批量转换为 .cbz

与阅读器会话独立：菜单「工具 → 批量转换为 .cbz」打开**独立 OS 进程**，且为**全局单例**（不嵌在阅读器里，也不同于按 owner 的 `log-{owner}`）。阅读器调用 `open_convert_window` → `tool_process::open`；宿主为 `SuperManGa --tool-convert`（互斥 / flock + 唤醒 IPC）。同一套 `tool_process` 注册表预留给日后的书架宿主。UI：`convert.html` / `ConvertApp.vue`；打包逻辑在 Rust `convert/`。

- 拖入或经顶栏选择文件 / 文件夹后加入队列，串行转为同目录 `.cbz`（已是 CBZ 则跳过；未加密 ZIP 改后缀或复制；加密 ZIP / RAR / CBR / 7z / PDF / 电子书则抽图后打包，**保留压缩包内目录结构**）。选文件夹或拖入文件夹时，仅收录可转换扩展名；「读取子文件夹」默认关，开启后才进入子文件夹。
- 打包默认 **Store**（图片已压缩，避免二次 Deflate）。
- 队列为 flex 行：文件名占剩余宽度并可换行；状态列按文案/图标收缩对齐（非固定百分比）。
- 顶栏左侧：选择文件（primary）、选择文件夹、读取子文件夹（`recursiveSubdirs`，默认关）。顶栏右侧：窗口置顶（`alwaysOnTop`，默认开）。底栏左侧：设置。底栏右侧：清空（`clean` 图标，悬停 warning）。转换选项在设置弹层：启用密码本（与阅读器共用列表，启用开关独立，默认开；可打开密码本管理）、PDF 栅格化、加密 .cbz（AES-256，默认关；开启后才显示密码框）、转换后移入回收站。配置写入 `reader.json` 的 `convert` 键。
- 源文件加密时先试密码本（进度写入该行状态文案），失败再暂停队列弹密码框（可勾选加入密码本）；进度事件 `convert-progress`（UI 显示百分比）。
- 日志窗（`log.html` / `LogApp.vue`）清空按钮同为 `clean` 图标 + 悬停 warning。

---

## 5. 跨平台差异

| 能力 | Windows | macOS | Linux | 备注 |
|---|:---:|:---:|:---:|---|
| 阅读核心（打开 / 翻页 / 章节 / 书签） | ✓ | ✓ | ✓ | |
| `comic` / `neural` / `cover` 协议 | ✓ | ✓ | ✓ | **Origin 不同**：Win/Android 为 `http://*.localhost`；其他为 `scheme://localhost` |
| 书籍目录类型图标 | ✓ | 尽力 | 尽力 | Win 壳图标完整；其它平台可能回退 |
| pdfium | ✓ | ✓ | ✓ | `fetch-pdfium` / CI 按目标 triple 拉取；包内只有库文件（Win 在 exe 同级，macOS 在 `Contents/Resources/`，Linux 在 `/usr/lib/SuperManGa/`） |
| 系统字体列表 | ✓ | ✓ | ✓ | |
| 多数 OCR（manga-ocr、Paddle、MIT-48、EasyOCR） | ✓ | ✓ | ✓ | 需 ORT + 资源包 |
| ORT / 神经超分 | ✓ | ✓ | ✓ | CUDA 等视平台与资源 |
| **WebView2 启动检测** | ✓ | — | — | 便携版无安装器引导；缺失则退出。安装包可引导安装 WebView2 |
| **文件关联 / 右键菜单** | ✓ | — | — | 设置内注册；`association.rs` |
| **Windows Media OCR** | ✓ | — | — | `ocr/win_ocr.rs` |
| 主实例互斥 | ✓ | ✓ | ✓ | Win 互斥 / Unix flock；仅主实例自动恢复上次漫画 |
| **启动器再开新实例** | ✓ | ✗* | ✓† | Win 开始菜单 / Linux 应用菜单常再启进程；\*macOS 启动台与 Dock 左键同走 `'rapp'` 聚焦；†任务栏仍多聚焦 |
| 任务栏/Dock「打开新窗口」 | ✓ | ✓ | ✓ | Win Jump List / macOS Dock 菜单 / Linux `.desktop` Actions → 再启进程 |
| **HWND 原生窗口图标** | ✓ | — | — | `window_state::apply_native_window_icons` |
| **Windows 安装包 / portable zip** | ✓ | — | — | NSIS `*-setup.exe` + `pack-portable.mjs`；安装版可应用内自更新 |
| keyring 密钥 | ✓ | ✓ | ✓ | `keyring` 启用各平台原生后端；失败或超出系统凭据长度则 **文件加密回退**（便携可复制） |

---

## 6. 国际化（i18n）

界面语言：`zh-CN`、`zh-TW`、`en`、`ja`、`ko`（定义于 [`src/i18n.ts`](../src/i18n.ts)）。系统语言标签会映射到上述集合，无法匹配时回退 `en`。启动时若 `reader.json` 已有 `locale`，Rust 会把它注入 `__SUPERMANGA_BOOT__`，界面在首次绘制前就使用该语言。

修改文案后请运行：

```bash
node scripts/check-i18n.mjs
```

脚本会：

1. 校验五种 locale 的 key 集合一致；
2. 扫描 `src/` 中 `$t('…')` / `t('…')` 是否都有定义。

翻译目标语言列表与 UI locale 不完全相同（OCR / 翻译可选用更多内容语言标签）。

---

## 7. 附录：格式支持与许可

### 阅读格式摘要

- 文件夹、`.zip`、`.cbz`、`.epub`：打开即可翻页；EPUB 按 spine 抽图（偏固定版式漫画），几乎无图的文字 EPUB 会提示找不到图片。
- `.rar`、`.cbr`、实体 `.7z`、`.pdf`，以及不能随机读取的 `.mobi` / `.azw3` / `.azw`：解压 / 抽取 / 渲染到缓存，进度约每秒上报 24 次。解压只写出页面文件；量尺寸按阅读模式在显示时按需进行。缓存目录保留压缩包层级；清单版本不匹配则重新抽取。缓存完整有效时，打开阅读直接读缓存页。
- `.mobi` / `.azw3` / `.azw`：无 DRM 且可随机读取时直接按资源区抽图；不能随机读取时走上面的缓存抽取。有 DRM 明确拒绝。不支持 KFX。

批量转 `.cbz` 见 [§4 H) 工具](#h-工具批量转换为-cbz)。

解压类进度在底部进度条用 warning 色段显示（优先级：超分/翻译 → 解压 → 量尺寸）。进度事件限频，避免堵住界面。单页 / 双页按渲染与预取按需量尺寸；滚动模式在后台补全书尺寸，视口页可先量。

### UnRAR

读取 RAR / CBR 时使用 [unrar](https://www.rarlab.com/) 官方解压库（经 `unrar-ng`，仅解压）。
UnRAR 许可条件与本项目代码分开，不能视为项目许可证的一部分。说明见 [RARLAB](https://www.rarlab.com/license.htm)。

### PDF 与 pdfium

- 无 pdfium
  - **未加密** 且 **关闭栅格化**：直接抽图（lopdf 按页序，再字节扫描） ← 「路径 A」
  - **已加密** 或 **开启栅格化**：尝试下载 pdfium，成功后走 B1 或 B2，失败则报错（不静默改走抽图）
- 有 pdfium
  - **开启栅格化**：走整页栅格化（缓存键 `pdf-r`） ← 「路径 B1」
  - **关闭栅格化**：导出内嵌原始图片（缓存键 `pdf-i`） ← 「路径 B2」

关闭栅格化抽图时，若图片流外层还有 `FlateDecode` 等包装（例如 `[/FlateDecode /DCTDecode]`），会先解开包装再导出原来的 jpg / png / gif / webp。

**栅格化与加密均强依赖 pdfium**，下载失败则报错，不静默改走「路径 A」抽图（仅「无 pdfium + 未加密 + 关闭栅格化」才走 A）。

缓存键区分 `pdf-r` / `pdf-i`，切换开关会清另一模式缓存，当前正在看的 PDF 会取消旧任务并按新路径重开。

B1 后台全书预渲，打开时用 MediaBox 先填尺寸，解压队列从当前页向两侧辐射（先往后再往前）。

---

## 8. 附录：文字检测器导出

用 [`tools/export-detectors`](../tools/export-detectors) 导出 ONNX → [`tools/pack-data`](../tools/pack-data) 打成 `detector-*-v*.zip` → 上传 Release tag **`data`**。

需要 Python 3.10+；源权重本仓库不收录。

<details>
<summary>如何取得源权重</summary>

- **DBNet**（`detect-20241225.ckpt`）：可从 manga-image-translator 下载 [detect-20241225.ckpt](https://github.com/zyddnys/manga-image-translator/releases/download/beta-0.3/detect-20241225.ckpt)。或在 [Saber-Translator](https://github.com/MashiroSaber03/Saber-Translator) 的 `models/default/` / [BallonsTranslator](https://github.com/dmMaze/BallonsTranslator) 的 `data/models` 获取。
- **YSGYolo**（`ysgyolo_*.pt`）：Hugging Face [`YSGforMTL/YSGYoloDetector`](https://huggingface.co/YSGforMTL/YSGYoloDetector)。
- **SaberYOLO**（`saber_yolo.pt`）：从 [Saber-Translator Releases](https://github.com/MashiroSaber03/Saber-Translator/releases) 的 `models.zip` 分卷或完整安装包的 `models/saber_yolo/` 获取。
- **CTD**：`pack-data` 直接下载 MIT 公开 ONNX，无需本地导出。

</details>

```bash
cd tools/export-detectors
pip install -r requirements.txt

python export_yolo.py --weights path/to/ysgyolo_*.pt --out out/ysgyolo.onnx
python export_yolo.py --weights path/to/saber_yolo.pt --out out/saber_yolo.onnx --obb
python export_default_dbnet.py --weights path/to/detect-20241225.ckpt --out out/detect-20241225.onnx --saber-root path/to/Saber-Translator-main

cd ../pack-data
python pack.py --only detector
# 将 data/detector-*-v*.zip 与 manifest.json 上传到 Release tag `data`
```

## 9. 附录：与 Saber-Translator 的差异

检测与气泡合并移植自 [Saber-Translator](https://github.com/MashiroSaber03/Saber-Translator) 的 `src/core/detector`（CTD / DBNet / YSGYolo / SaberYOLO、行合并、阅读顺序、SaberYOLO 二次拆分）。实现在 [`src-tauri/src/ocr/detector`](../src-tauri/src/ocr/detector)。Saber 用像素和 shapely；这里的框是页面归一化四边形，分割里「5 像素」一类固定阈值是近似。

两边从主检测器到 SaberYOLO 精修是同一条可选路径。「启用辅助 YSGYolo 检测」默认关；主检测器已是 YSGYolo 时不再叠一次。Saber 的检测器只出框，精确文字掩膜另跑一遍 Default（DBNet），给后面的擦字用。

```mermaid
block-beta
  columns 2
  s0["Saber-Translator"] m0["SuperManGa"]
  s1["主检测器"] m1["主检测器"]
  s2["文本行"] m2["文本行"]
  s3["辅助 YSGYolo（可选）"] m3["辅助 YSGYolo（可选）"]
  s4["合并成气泡"] m4["合并成气泡"]
  s5["去包含、合并重叠、阅读顺序"] m5["去包含、合并重叠、阅读顺序"]
  s6["SaberYOLO 精修（可选）"] m6["SaberYOLO 精修（可选）"]
  s7["OCR"] m7["按引擎 OCR"]
  s8["48px 再跑一遍，只留颜色"] m8["无独立取色"]
  s9["翻译"] m9["翻译"]
  s10["纯色或 LaMA 擦字"] m10["不擦原图"]
  s11["画进干净页"] m11["译文叠在原图上"]
  s0 --> s1
  s1 --> s2
  s2 --> s3
  s3 --> s4
  s4 --> s5
  s5 --> s6
  s6 --> s7
  s7 --> s8
  s8 --> s9
  s9 --> s10
  s10 --> s11
  m0 --> m1
  m1 --> m2
  m2 --> m3
  m3 --> m4
  m4 --> m5
  m5 --> m6
  m6 --> m7
  m7 --> m8
  m8 --> m9
  m9 --> m10
  m10 --> m11
  classDef saber fill:#fff3bf,stroke:#e6c200,color:#332701
  classDef smg fill:#d3f9d8,stroke:#2f9e44,color:#0b3d1e
  classDef gap fill:#f1f3f5,stroke:#adb5bd,color:#495057
  class s0,s1,s2,s3,s4,s5,s6,s7,s8,s9,s10,s11 saber
  class m0,m1,m2,m3,m4,m5,m6,m7,m9,m11 smg
  class m8,m10 gap
```

| 环节 | Saber-Translator | SuperManGa |
|---|---|---|
| 主检测器 | Default（DBNet）、CTD、YSGYolo、SaberYOLO | 同一组，id 为 `dbnet` / `ctd` / `yolo` / `saber_yolo`；可关 |
| 辅助 YSGYolo | 可选，默认关。置信度 0.4。主检测没盖住的框补上；一个辅助框包住若干小框且面积够大时，用它换掉那些小框 | 设置项「启用辅助 YSGYolo 检测」，规则与默认相同 |
| 行合并 | 像素距离；可选按边长比断开过远的边（默认阈值 0，等于不切） | 同一套合并与最小生成树分割；没有边长比开关 |
| SaberYOLO 精修 | 参考框中心落在气泡内，或与气泡重叠达到阈值，才参与拆分；有行分不进去就放弃这一块 | 控制流相同。NMS 之后多一步：一个框若包住至少两个更小的框，丢掉这个大框 |
| MangaOCR | 每个气泡外接矩形缩成 224，官方 `manga-ocr` 认一次 | 同样整框一次；ONNX 编码器 + 解码器贪心 |
| 48px | 每行透视到高 48，beam search（k=5）。颜色头接在解码隐状态上 | `ocr-48px-ctc.onnx`，CTC 一次前向。导出里带颜色通道时，字色从同一次输出里读 |
| 其他识别 | Paddle、百度 OCR、PaddleOCR-VL、视觉模型 | Paddle（有气泡则按行）、Windows Media OCR、EasyOCR。没有百度 OCR、VL、视觉 OCR |
| 字色 | 独立步骤：每行再跑一遍 48px，丢掉文字，只平均前景色和背景色。`useAutoTextColor` 打开才写进气泡 | MangaOCR / Paddle / 系统 OCR / EasyOCR 在框边采样，暗的当墨、亮的当纸。仅 MIT-48px 在颜色头有结果时改用模型字色。「文字颜色 → 自动识别」默认关，浮层用设置里的固定颜色 |
| 译文 | 写入气泡，可校对；再擦掉原文并重画 | 在线翻译后叠在阅读器上。没有 LaMA 修复，也不导出擦干净的页 |

