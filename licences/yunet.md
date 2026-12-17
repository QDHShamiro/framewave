# YuNet face model

Framewave does not ship this model. `framewave setup face` downloads it on
request into `~/.framewave/models` (or `FRAMEWAVE_HOME/models`), checks its
size and SHA-256 and saves this information next to it as
`face_detection_yunet_2026may.onnx.LICENSE.txt`.

| | |
|---|---|
| Model | YuNet face detector, `face_detection_yunet_2026may.onnx` |
| Licence | MIT |
| Source | OpenCV Zoo, YuNet (c) 2020 Shiqi Yu |
| URL | https://media.githubusercontent.com/media/opencv/opencv_zoo/main/models/face_detection_yunet/face_detection_yunet_2026may.onnx |
| Size | 229738 bytes |
| SHA-256 | `ebafce4e3c118d6554634be5c27ab333b4c047a9a8c3faf1d7cf93101c22f0f0` |
| Notice | trained on WIDER FACE (dataset licence CC BY-NC-ND 4.0); the weights are published under MIT |

Project page: https://github.com/opencv/opencv_zoo/tree/main/models/face_detection_yunet

The model runs on the CPU through [tract](https://github.com/sonos/tract)
(MIT or Apache-2.0). Framewave uses it to find faces in your own videos; no
picture leaves your PC.
