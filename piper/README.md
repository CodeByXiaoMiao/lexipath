# LexiPath Piper voice files

LexiPath 使用 Piper 的美式英语音色 `en_US-lessac-medium`。

发布后的目录结构应为：

```text
LexiPath.exe
└─ piper\
   ├─ piper.exe
   ├─ Piper 运行所需的 DLL 文件
   ├─ temp\
   └─ models\
      ├─ en_US-lessac-medium.onnx
      └─ en_US-lessac-medium.onnx.json
```

Piper 官方音色试听和下载地址：

- https://rhasspy.github.io/piper-samples/
- https://tderflinger.github.io/piper-docs/about/voices/download/

也可以通过环境变量指定路径：

```powershell
$env:LEXIPATH_PIPER = "C:\\path\\to\\piper.exe"
$env:LEXIPATH_PIPER_MODEL = "C:\\path\\to\\en_US-lessac-medium.onnx"
```

模型的 `.onnx.json` 配置文件必须与 `.onnx` 文件放在同一目录。
