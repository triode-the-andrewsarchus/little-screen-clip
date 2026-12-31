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
