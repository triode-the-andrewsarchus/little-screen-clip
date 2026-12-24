"""Rectify, match and project disparity to the oriented reference image."""
import cv2 as cv
import numpy as np


def sgbm(left, right, span):
    matcher = cv.StereoSGBM_create(
        minDisparity=0, numDisparities=span, blockSize=5, P1=8 * 25, P2=32 * 25,
        disp12MaxDiff=1, uniquenessRatio=12, speckleWindowSize=64, speckleRange=2,
        mode=cv.STEREO_SGBM_MODE_SGBM_3WAY,
    )
    padded = [cv.copyMakeBorder(im, 0, 0, span, 0, cv.BORDER_REPLICATE) for im in (left, right)]
    return matcher.compute(*padded)[:, span:].astype(np.float32) / 16.


def rectify(pos, reference, view):
    size = tuple(reference["size"])
    r, t = pos
    r0, r1, p0, p1, _, _, _ = cv.stereoRectify(
        reference["k"], None, view["k"], None, size, r, t.reshape(3, 1),
        flags=cv.CALIB_ZERO_DISPARITY, alpha=-1.,
    )
    axis = 0 if abs(p1[0, 3]) > abs(p1[1, 3]) else 1

    def warp(v, rotation, projection):
        coords = cv.initUndistortRectifyMap(v["k"], None, rotation, projection, size, cv.CV_32FC1)
        gray = cv.remap(v["gray"], *coords, cv.INTER_LINEAR)
        valid = cv.remap(v["mask"], *coords, cv.INTER_NEAREST)
        return gray, valid

    a, ma = warp(reference, r0, p0)
    b, mb = warp(view, r1, p1)
    clockwise = p1[axis, 3] > 0.
    return (a, b, ma, mb), r0, p0, axis, clockwise, abs(p1[axis, 3])


def sample_direction(arr, axis, flip):
    if axis == 1:
        arr = arr.T
    if flip:
        arr = arr[:, ::-1]
    return np.ascontiguousarray(arr)


def match(pos, reference, view):
    imgs, rotation, k, axis, flip, fb = rectify(pos, reference, view)
    a, b, ma, mb = [sample_direction(im, axis, flip) for im in imgs]
    span = max(32, min(512, 16 * int(np.ceil(a.shape[1] * 0.42 / 16))))
    clahe = cv.createCLAHE(2.0, (8, 8))
    left, right = clahe.apply(a), clahe.apply(b)
    d = sgbm(left, right, span)
    rev = sgbm(right[:, ::-1].copy(), left[:, ::-1].copy(), span)[:, ::-1]
    row, x = np.indices(d.shape)
    right_x = np.rint(x - d).astype(np.int32)
    col = np.clip(right_x, 0, d.shape[1] - 1)
    other = rev[row, col]
    disagreement = np.abs(d - other)
    valid = ((d >= 1.0) & (other >= 1.0) & (right_x >= 0)
             & (disagreement <= 1.25) & (ma != 0) & (mb[row, col] != 0))
    texture = cv.blur(np.abs(cv.Sobel(left, cv.CV_32F, 1, 0, ksize=3)), (7, 5))
    confidence = np.clip(texture / 40., 0., 1.) * np.clip(d / 12., 0., 1.)
    confidence *= np.clip(1.0 - disagreement / 2.0, 0., 1.)
    valid &= confidence >= 0.10
    depth = np.divide(fb, d, where=valid, out=np.zeros_like(d))
    confidence[~valid] = 0.

    def undo(im):
        if flip:
            im = im[:, ::-1]
        return im.T if axis == 1 else im

    h, w = reference["gray"].shape
    y, x = np.indices((h, w), dtype=np.float32)
    xy = np.dstack((x, y))
    src = cv.undistortPoints(xy.reshape(-1, 1, 2), reference["k"], None, R=rotation, P=k)
    src = src.reshape(h, w, 2)

    def back(im):
        return cv.remap(undo(im), src, None, cv.INTER_NEAREST)

    kc = reference["k"]
    along = ((x - kc[0, 2]) * rotation[2, 0] / kc[0, 0]
             + (y - kc[1, 2]) * rotation[2, 1] / kc[1, 1] + rotation[2, 2])
    z = np.divide(back(depth), along, where=along > 0.0, out=np.zeros_like(x))
    c = np.where(z > 0.0, back(confidence), 0.)
    return z, c


def fuse(planes, trust):
    if len(planes) == 1:
        z, conf = planes[0]
        return z, (conf * trust).astype(np.float32)
    z, confidences = (np.stack(component) for component in zip(*planes))
    valid = confidences > 0.
    count = valid.sum(axis=0)
    ordered = np.sort(np.where(valid, z, np.inf), axis=0)
    which = (np.maximum(count, 1) - 1) // 2
    median = np.take_along_axis(ordered, which[None], axis=0)[0]
    median = np.where(count > 0, median, 0.)
    agreement = valid & (np.abs(z - median) <= 0.10 * median)
    inliers = agreement.sum(axis=0)
    weights = np.where(agreement, confidences, 0.)
    sum_weights = weights.sum(axis=0)
    accepted = (inliers > count // 2) & (sum_weights > 0.)
    depth = np.divide(np.sum(z * weights, axis=0), sum_weights,
                      where=accepted, out=np.zeros_like(median))
    confidence = np.where(accepted, np.minimum(1., sum_weights * trust), 0.)
    return depth, confidence.astype(np.float32)
