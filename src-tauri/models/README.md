# Bundled OCR models

Both run on the user's machine through `rten`. Nothing is downloaded at build or run time.

| File | What it does | Source | Licence | SHA-256 |
|---|---|---|---|---|
| `text-detection-ppocrv6-tiny.onnx` | Finds the text (`src/formats/ocr_detect.rs`) | PP-OCRv6 tiny, `inference.onnx` from https://huggingface.co/PaddlePaddle/PP-OCRv6_tiny_det_onnx, unchanged. Copyright PaddlePaddle Authors | Apache-2.0, `LICENSE-APACHE-2.0.txt` | `193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8` |
| `text-recognition.onnx` | Reads the text (`vendor/ocrs`) | Robert Knight's `ocrs` models, https://huggingface.co/robertknight/ocrs | CC-BY-SA-4.0 (https://creativecommons.org/licenses/by-sa/4.0/) | `86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5` |
