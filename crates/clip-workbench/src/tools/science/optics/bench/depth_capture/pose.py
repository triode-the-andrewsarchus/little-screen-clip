"""Sparse registration for a reference-oriented depth capture."""
import cv2 as cv
import numpy as np
from scipy.optimize import least_squares
from scipy.sparse import lil_matrix


def features(view, sift):
    gray = cv.createCLAHE(2.0, (8, 8)).apply(view["gray"])
    keys, descr = sift.detectAndCompute(gray, view["mask"])
    xy = np.array([key.pt for key in keys], np.float64).reshape(-1, 2)
    return xy, descr


def mutual_matches(ref, other):
    a, b = ref[1], other[1]
    if a is None or b is None or min(len(a), len(b)) < 8:
        return np.empty(0, np.int32), np.empty((0, 2))
    matcher = cv.BFMatcher(cv.NORM_L2)

    def ratio(first, second):
        return {m.queryIdx: m.trainIdx for m, n in matcher.knnMatch(first, second, k=2)
                if m.distance < 0.77 * n.distance}

    forward, reverse = ratio(a, b), ratio(b, a)
    pair = [(i, j) for i, j in forward.items() if reverse.get(j) == i]
    i, j = np.asarray(pair, dtype=np.int32).reshape(-1, 2).T
    return i, other[0][j]


def bearings(xy, k):
    return cv.undistortPoints(xy, k, None).reshape(-1, 2)


def triangulate(a, b, r, t):
    p0 = np.eye(3, 4)
    p1 = np.column_stack((r, t))
    h = cv.triangulatePoints(p0, p1, a.T, b.T).T
    with np.errstate(divide="ignore", invalid="ignore"):
        world = h[:, :3] / h[:, 3:]
    facing = (world[:, 2] > 0) & ((world @ r.T + t)[:, 2] > 0)
    return world, facing & np.isfinite(world).all(axis=1)


def parallax(a, b, r):
    first = np.column_stack((a, np.ones(len(a))))
    second = np.column_stack((b, np.ones(len(b)))) @ r
    first /= np.linalg.norm(first, axis=1)[:, None]
    second /= np.linalg.norm(second, axis=1)[:, None]
    return np.degrees(2 * np.arcsin(np.minimum(1.0, 0.5 * np.linalg.norm(first - second, axis=1))))


def estimate_pair(reference, other, i, xy):
    result = {"indices": i, "xy": xy, "matches": len(i), "pose": None}
    if len(i) < 24:
        result["message"] = "Too few shared features"
        return result
    a = bearings(reference["xy"][i], reference["k"])
    b = bearings(xy, other["k"])
    f = min(reference["k"][0, 0], other["k"][0, 0])
    essential, mask = cv.findEssentialMat(
        a, b, np.eye(3), method=cv.USAC_MAGSAC, prob=0.999, threshold=1.0 / f,
    )
    if essential is None:
        result["message"] = "Camera motion could not be recovered"
        return result
    choices = [cv.recoverPose(e, a, b, np.eye(3), distanceThresh=100., mask=mask.copy())
               for e in np.split(essential, essential.shape[0] // 3)]
    count, r, t, mask, _ = max(choices, key=lambda v: v[0])
    keep = mask[:, 0] != 0
    angles = parallax(a[keep], b[keep], r)
    median = float(np.median(angles)) if count else 0.
    good = np.count_nonzero(angles > 0.6)
    _, flat = cv.findHomography(reference["xy"][i], xy, cv.RANSAC, 1.5)
    # If almost everything fits a homography, two views alone give weak
    # evidence that translation rather than image rotation was recovered.
    if count < 18 or good < 16 or median < 0.45 or (flat is not None and flat.mean() > 0.95):
        result["message"] = "Little usable parallax · move sideways farther"
        return result
    points, front = triangulate(a[keep], b[keep], r, t.ravel())
    result.update(pose=(r, t.ravel()), ids=i[keep][front], points=points[front],
                  parallax=median, inliers=int(count))
    return result


def extend_pose(pair, seeds, view):
    have = np.array([int(i) in seeds for i in pair["indices"]])
    if have.sum() < 14:
        return None
    p3 = np.array([seeds[int(i)] for i in pair["indices"][have]])
    xy = pair["xy"][have]
    ok, rv, t, inliers = cv.solvePnPRansac(
        p3, xy, view["k"], None, iterationsCount=800, reprojectionError=2.0,
        confidence=0.999, flags=cv.SOLVEPNP_EPNP,
    )
    if not ok or inliers is None or len(inliers) < max(12, len(p3) // 3) or np.linalg.norm(t) < 0.06:
        return None
    use = inliers[:, 0]
    rv, t = cv.solvePnPRefineLM(p3[use], xy[use], view["k"], None, rv, t)
    return cv.Rodrigues(rv)[0], t.ravel()


def spread(ids, xy, size, max_per_tile=7):
    tiles = {}
    for idx in ids:
        tile = tuple((xy[idx] / size * [8, 6]).astype(int))
        items = tiles.setdefault(tile, [])
        if len(items) < max_per_tile:
            items.append(idx)
    return sorted(i for ids in tiles.values() for i in ids)


def bundle_observations(reference, pairs, cameras, indices):
    # Keep a single point index across all cameras that see each seed.
    lookup = {idx: j for j, idx in enumerate(indices)}
    observations = [(0, j, reference["xy"][idx]) for idx, j in lookup.items()]
    for i in cameras:
        for idx, xy in zip(pairs[i]["indices"], pairs[i]["xy"]):
            if idx in lookup:
                observations.append((i, lookup[idx], xy))
    return map(np.asarray, zip(*observations))


def bundle_layout(camera, track, cam_idx, point_count, pivot_offset):
    # Every residual depends only on one camera and one 3D point.
    n_pose = 6 * len(cam_idx)
    layout = lil_matrix((2 * len(track) + 1, n_pose + 3 * point_count), dtype=np.int8)
    for j, (i, point) in enumerate(zip(camera, track)):
        start = n_pose + 3 * point
        layout[2*j:2*j+2, start:start+3] = 1
        if i:
            start = 6 * cam_idx[i]
            layout[2*j:2*j+2, start:start+6] = 1
    layout[-1, pivot_offset+3:pivot_offset+6] = 1
    return layout.tocsr()


def bundle(reference, views, pairs, poses, seeds, pivot):
    # Reference camera and its intrinsics are fixed. Pin one translation
    # norm to remove the remaining scale gauge. Other views share 3D tracks.
    indices = spread(seeds, reference["xy"], reference["size"])
    if len(indices) < 16:
        return poses
    cameras = sorted(poses)
    cam_idx = {i: j for j, i in enumerate(cameras)}
    pivot_offset = 6 * cam_idx[pivot]
    n_pose = 6 * len(cameras)
    camera, track, target = bundle_observations(reference, pairs, cameras, indices)
    layout = bundle_layout(camera, track, cam_idx, len(indices), pivot_offset)
    slots = {i: np.flatnonzero(camera == i) for i in [0, *cameras]}
    p0 = np.concatenate([np.r_[cv.Rodrigues(poses[i][0])[0].ravel(), poses[i][1]]
                         for i in cameras] + [np.array([seeds[i] for i in indices]).ravel()])

    def residual(v):
        p3 = v[n_pose:].reshape(-1, 3)
        error = np.empty_like(target)
        for i, rows in slots.items():
            p = p3[track[rows]]
            if i:
                at = 6 * cam_idx[i]
                p = p @ cv.Rodrigues(v[at:at+3])[0].T + v[at+3:at+6]
            q = p @ views[i]["k"].T
            error[rows] = q[:, :2] / np.maximum(1e-5, q[:, 2:]) - target[rows]
        scale = (np.linalg.norm(v[pivot_offset+3:pivot_offset+6]) - 1.) * 100.
        return np.r_[error.ravel(), scale]

    with np.errstate(over="ignore", invalid="ignore", divide="ignore"):
        fit = least_squares(residual, p0, jac_sparsity=layout, loss="soft_l1",
                            f_scale=1.0, x_scale="jac", max_nfev=26)
    if not np.isfinite(fit.x).all() or np.median(np.abs(residual(fit.x))) > 1.75:
        return poses
    refined = {}
    for i in cameras:
        at = 6 * cam_idx[i]
        refined[i] = cv.Rodrigues(fit.x[at:at+3])[0], fit.x[at+3:at+6]
    return refined


def register(views, progress, anchor=None):
    reference = views[0]
    sift = cv.SIFT_create(nfeatures=4600)
    first = features(reference, sift)
    reference["xy"] = first[0]
    pairs = {}
    for i in range(1, len(views)):
        progress(f"Matching view {i} of {len(views)-1}")
        ids, xy = mutual_matches(first, features(views[i], sift))
        pairs[i] = estimate_pair(reference, views[i], ids, xy)
    accepted = [i for i in pairs if pairs[i]["pose"] is not None]
    if not accepted:
        return {}, pairs, None
    # A measured pair fixes the scale directly. Transferring its baseline
    # through a PnP estimate can amplify the error of a short baseline.
    pivot = anchor if anchor in accepted else max(
        accepted, key=lambda i: pairs[i]["inliers"] * min(6., pairs[i]["parallax"]))
    seed = pairs[pivot]
    seeds = dict(zip(seed["ids"], seed["points"]))
    poses = {pivot: seed["pose"]}
    for i in accepted:
        if i != pivot:
            pose = extend_pose(pairs[i], seeds, views[i])
            if pose is None:
                pairs[i]["message"] = "Insufficient overlap with the other views"
            else:
                poses[i] = pose
    progress("Refining camera positions")
    poses = bundle(reference, views, pairs, poses, seeds, pivot)
    return poses, pairs, pivot
