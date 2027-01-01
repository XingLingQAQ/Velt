# Velt｜Windows 原生任务管理器 · 中文宣传片

打开 dist/promo-v2/Velt.mp4。72 秒，1920 × 1080，30 fps，H.264 + 48 kHz 立体声 AAC。画面自带中文字幕，独立 SRT 用于二次剪辑。Velt-cover.jpg 是封面，Velt-shots.jpg 是 24 帧分镜，Velt-icons.jpg 是图标校对图。Velt-mix.wav 为编码增益前的混音。

## 重制

在项目根目录运行：

    pwsh -File ./promo/render.ps1 -PreviewOnly
    pwsh -File ./promo/render.ps1

完整渲染覆盖同名交付文件。单帧检查：node promo/film.cjs frame 4.8 8 11.8 34.35。preview.cjs 逐档压缩检查图，严格低于 900000 字节；视频使用原始 RGBA 帧，不经过 JPEG。

迁移到另一台 Windows 电脑需 Node.js 22+、微软雅黑、Arial、Consolas、Python 3.12、NumPy 2.3.5、SciPy 1.15.3 和带 libx264 的 FFmpeg。运行 npm install --prefix promo。FFmpeg 不在 PATH 时设置 FFMPEG 指向可执行文件。保留 README.md、assets/velt-icon.svg 和 docs/showcase/zh-CN 的截图。

## 剪辑与音频

0–10 秒：标志、进程档案、Chrome 内存占用；10–18 秒：应用汇总与 Ctrl 固定排序；18–30 秒：CPU、逻辑处理器、热力图；30–38 秒：本机 3000 端口；38–44 秒：自动清理；44–52 秒：浮窗排序、明暗切换；52–58 秒：默认任务管理器；58–64 秒：单文件便携版；64–72 秒：项目地址。

film.cjs 负责镜头，footage.cjs 将图标贴回对应的界面行。项目展示截图来自 v0.3.2，功能和便携版体积参照 v0.3.5 的说明。镜头里的点击、拖动、开关、示例曲线和热力图为动画演示，不改变系统设置。开头的节奏和档案空间参考 BV1RHCQzwEzY，图形与声音为本片制作。

cues.json 每项为起止秒、显示字幕、可选朗读文本。score.py 制作配乐、按键音效、混音与字幕。已附普通话干声 assets/voice.wav，常规渲染不需要语音模型。重录时在 Python 3.12 环境安装 onnxruntime 1.22.1、misaki[zh] 0.9.4，使用 onnx-community/Kokoro-82M-v1.0-ONNX 的 model_quantized.onnx、tokenizer.json 和 kokoro-js 1.2.1 的 zf_xiaoxiao.bin，依次放在 target/film/model.onnx、target/film/tokenizer.json、target/film/package/voices/zf_xiaoxiao.bin。运行 python promo/voice.py 后完整重制。

## 图标来源

Chrome、VS Code、Rust、Docker、Discord、Steam、Node.js、PostgreSQL、Redis 来自 Iconify Logos（https://github.com/gilbarbara/logos%EF%BC%89%EF%BC%8CVS Code 去除了不兼容的蒙版。Windows Terminal 来自 https://github.com/microsoft/terminal/blob/main/res/terminal/Terminal.svg ，资源管理器取自本机 explorer.exe。各标志仅用于识别相应软件，权益归各自所有者。
