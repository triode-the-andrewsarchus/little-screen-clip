`silence.aac` is a small generated stereo silence fixture, not a downloaded
recording. It tests compressed-audio probing without requiring an FFmpeg
executable during tests. Generation command:

```sh
ffmpeg -f lavfi -i anullsrc=r=44100:cl=stereo -t 0.05 -c:a aac -f adts silence.aac
```

`red.hevc` contains one synthetic 32 × 32 red frame. The BPG decoder tests
crop it to odd dimensions, checking both color and grayscale output. Generate
it with

```sh
ffmpeg -v error -f lavfi -i color=red:s=32x32 -frames:v 1 -c:v libx265 \
    -x265-params pools=none:frame-threads=1:log-level=error:info=0 -f hevc red.hevc
```

`resize.webm` is one second of silent red VP8 keyframes. Its height changes
from 180 to 90 to 1 and back to 180. A decoder can incorrectly drop the thin
frames or signal end of stream early. Generate it in an empty directory with

```sh
for h in 180 90 1; do
    ffmpeg -nostdin -loglevel error -f lavfi -i color=c=red:s=320x180:r=8 \
        -vf scale=320:$h -frames:v 2 -g 1 -c:v libvpx -threads 1 \
        -flags +bitexact -fflags +bitexact "$h.webm"
done
printf 'file %s.webm\n' 180 90 1 180 > clips
ffmpeg -v error -f concat -i clips -map 0:v:0 -c copy -fflags +bitexact resize.webm
```
