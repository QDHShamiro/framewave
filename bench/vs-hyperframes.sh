#!/bin/bash
# Same job in Framewave and HyperFrames: a 10 s 4K clip -> 1080p30 MP4 with
# sound and a title for the first 3 s, CRF 18, software encoder.
# Needs: ffmpeg, framewave and hyperframes on PATH.
set -eu
dir=${1:-bench-out}
mkdir -p "$dir" && cd "$dir"
rm -rf hf fw.fw.json .framewave fw.mp4 hf.mp4
ffmpeg -hide_banner -loglevel error -y -f lavfi -i "testsrc2=size=3840x2160:rate=30:duration=10" \
  -f lavfi -i "sine=frequency=330:duration=10" -c:v libx264 -preset veryfast -crf 20 \
  -pix_fmt yuv420p -c:a aac -shortest src4k.mp4

framewave new fw.fw.json --media src4k.mp4 --preset landscape >/dev/null
framewave text fw.fw.json "Benchmark" --at 0 --duration 3 >/dev/null

hyperframes init hf --video src4k.mp4 --skip-transcribe --non-interactive --skip-skills --resolution 1080p >/dev/null
python - <<'PY'
import re
p = "hf/index.html"
s = open(p, encoding="utf-8").read()
s = re.sub(r"<!--\s*Add your clips here.*?-->", """<div id="title" class="clip" data-start="0" data-duration="3" data-track-index="1"
  style="position:absolute; left:0; right:0; top:46%; text-align:center; font-size:76px; font-weight:800; color:#fff">Benchmark</div>""", s, flags=re.S)
open(p, "w", encoding="utf-8").write(s)
PY

now() { python -c "import time; print(time.time())"; }
t0=$(now); framewave render fw.fw.json -o fw.mp4 --quality 18 --no-hardware >/dev/null; t1=$(now)
(cd hf && hyperframes render -o ../hf.mp4 --crf 18 --fps 30 --quiet >/dev/null); t2=$(now)
python - "$t0" "$t1" "$t2" <<'PY'
import sys
t0, t1, t2 = map(float, sys.argv[1:])
fw, hf = t1 - t0, t2 - t1
print(f"framewave   {fw:6.2f} s  ({10 / fw:.2f}x realtime)")
print(f"hyperframes {hf:6.2f} s  ({10 / hf:.2f}x realtime)")
print(f"framewave is {hf / fw:.1f}x faster")
PY
