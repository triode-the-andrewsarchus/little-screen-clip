"""Local optical depth worker. Only staged images and a versioned request are read."""
import json
import sys
from pathlib import Path
import cv2 as cv
import numpy as np
import pose
import stereo


def progress(text):
    print(text, file=sys.stderr, flush=True)


def load_view(path, info, size, default_focal):
    image = cv.imread(str(path), cv.IMREAD_GRAYSCALE)
    if image is None:
        raise ValueError("Could not read a prepared depth photo.")
    h, w = image.shape
    W, H = size
    scale = min(W / w, H / h)
    sw, sh = round(w * scale), round(h * scale)
    left, top = (W - sw) // 2, (H - sh) // 2
    padded = np.zeros((H, W), np.uint8)
    valid = padded.copy()
    padded[top:top + sh, left:left + sw] = cv.resize(image, (sw, sh), interpolation=cv.INTER_LINEAR)
    valid[top:top + sh, left:left + sw] = 255
    # Metadata and hand-entered equivalent focal lengths use the image diagonal.
    f = np.hypot(w, h) * (info.get("focal_35") or default_focal) / 43.2666
    fx, fy, cx, cy = info.get("intrinsics") or [f, f, (w - 1) / 2, (h - 1) / 2]
    sx, sy = sw / w, sh / h
    k = np.array([[fx * sx, 0., (cx + .5) * sx - .5 + left],
                  [0., fy * sy, (cy + .5) * sy - .5 + top], [0., 0., 1.]])
    return {"gray": padded, "mask": valid, "k": k, "size": size}


def supplied_poses(request):
    if request["rectified"]:
        # For rectified images the first photo is the left view. Each
        # reported center offset measures that same horizontal displacement.
        poses = {i: (np.eye(3), np.array([-1., 0., 0.]))
                 for i in range(1, len(request["views"]))}
        if len(poses) != 1:
            raise ValueError("A rectified stereo capture uses one right photo.")
        return poses
    if all(v.get("pose") is not None for v in request["views"][1:]):
        cameras = {}
        for i, view in enumerate(request["views"][1:], 1):
            a = np.array(view["pose"]).reshape(3, 4)
            r, t = a[:, :3], a[:, 3]
            if np.max(np.abs(r @ r.T - np.eye(3))) > .005 or np.linalg.det(r) < .99 or np.linalg.norm(t) <= 0.:
                raise ValueError("The supplied camera solution contains an invalid pose.")
            cameras[i] = r, t
        return cameras
    return None


def report_entry(pair, coverage=0.):
    return {"matches": pair.get("matches"), "inliers": pair.get("inliers"),
            "parallax": pair.get("parallax"), "coverage": float(coverage),
            "message": pair.get("message")}


def camera_poses(request, views):
    prescribed = supplied_poses(request)
    anchor = None
    if request["baseline_m"] > 0. and not request["poses_in_meters"]:
        anchor = request["baseline_view"]
    if prescribed is None:
        poses, pairs, pivot = pose.register(views, progress, anchor)
        if pivot != anchor:
            anchor = None
    else:
        poses, pairs = prescribed, {i: {} for i in prescribed}
    # Scale every registered translation together, using the same gauge
    # for all views and the fused reference plane.
    anchored = anchor in poses
    metric = anchored or request["poses_in_meters"]
    scale = request["baseline_m"] / np.linalg.norm(poses[anchor][1]) if anchored else 1.
    poses = {i: (r, t * scale) for i, (r, t) in poses.items()}
    return poses, pairs, metric, prescribed is not None


def run(root):
    request = json.loads((root / "request.json").read_text())
    cv.setNumThreads(4)
    cv.setRNGSeed(7)
    size = request["size"]
    views = [load_view(root / f"{i}.png", info, size, request["focal_35"])
             for i, info in enumerate(request["views"])]
    poses, pairs, metric, calibrated = camera_poses(request, views)
    planes, reports = [], {i: report_entry(pair) for i, pair in pairs.items()}
    for i, camera in poses.items():
        progress(f"Finding depth in view {i}")
        z, c = stereo.match(camera, views[0], views[i])
        coverage = np.count_nonzero(c) / c.size
        reports[i]["coverage"] = float(coverage)
        if coverage >= .015:
            planes.append((z, c))
        else:
            reports[i]["message"] = "Too little consistent depth · try another angle or lighting"
    if planes:
        trust = .95 if calibrated else (.66 if len(planes) > 1 else .45)
        depth, confidence = stereo.fuse(planes, trust)
    else:
        depth = confidence = np.zeros((size[1], size[0]), dtype=np.float32)
    both = np.stack((depth, confidence), axis=-1).astype("<f4")
    both.tofile(root / "depth.bin")
    result = {"metric": bool(metric), "views": [reports[i] for i in sorted(reports)]}
    print(json.dumps(result, allow_nan=False), flush=True)


if __name__ == "__main__":
    try:
        run(Path(sys.argv[1]))
    except (ValueError, OSError, cv.error, np.linalg.LinAlgError) as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
