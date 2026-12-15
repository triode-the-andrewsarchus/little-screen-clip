"""Train the original 48 kHz bass head and DI models on synthetic signals.
Requires PyTorch, NumPy and SciPy. Run in a scratch directory. No recordings.
"""
import json
from pathlib import Path

import numpy as np
import torch
from scipy.signal import lfilter

RATE = 48000
NAMES = ["Harbor", "Copper", "Divide"]
rng = np.random.default_rng(350)
torch.manual_seed(350)
torch.set_num_threads(4)
device = "cuda" if torch.cuda.is_available() else "cpu"


def low(x, hz):
    pole = np.exp(-2 * np.pi * hz / RATE)
    return lfilter([1 - pole], [1, -pole], x, axis=1)


def voices(x):
    # Clean head, warm asymmetric tube DI and a parallel upper-band drive.
    core = x + 0.3 * low(x, 180) - 0.19 * (low(x, 750) - low(x, 200))
    head = 0.48 * np.tanh(2.55 * core)
    hot = 5 * (1.2 * x - 0.48 * low(x, 330))
    tube = 0.28 * (np.tanh(hot + 0.16) - np.tanh(0.16)) + 0.36 * x
    grind = 0.18 * np.tanh(16 * (x - low(x, 450))) + 0.94 * low(x, 430)
    return np.stack([low(head, 7300), low(tube, 4500), low(grind, 6000)], axis=-1)


def examples():
    n = 4096
    t = np.arange(768)[None, :] / RATE
    x = np.zeros((n, t.size))
    for _ in range(5):
        hz = np.exp(rng.uniform(np.log(27), np.log(7000), (n, 1)))
        x += np.sin(2 * np.pi * hz * t + rng.uniform(0, 6.28, (n, 1)))
    x += rng.normal(size=x.shape) * rng.uniform(0, 0.7, (n, 1))
    x *= np.exp(rng.uniform(np.log(0.008), np.log(0.24), (n, 1)))
    x[:, :64] = 0
    x = x.clip(-1, 1)
    return [torch.tensor(v, device=device, dtype=torch.float32) for v in (x[:, :, None], voices(x))]


def export(net, head, h, c):
    weights = torch.cat([net.weight_ih_l0, net.weight_hh_l0], dim=1)
    for i, name in enumerate(NAMES):
        values = [weights, net.bias_ih_l0 + net.bias_hh_l0, h, c, head.weight[i], head.bias[i] - head(h)[0, 0, i]]
        model = dict(version="0.5.4", architecture="LSTM", sample_rate=RATE,
                     metadata=dict(name=name, modeled_by="Little Screen Clip"),
                     config=dict(input_size=1, hidden_size=net.hidden_size, num_layers=1),
                     weights=torch.cat([v.flatten() for v in values]).tolist())
        with Path(name.lower() + ".nam").open("x") as output:
            print(json.dumps(model), file=output)


def main():
    x, y = examples()
    net = torch.nn.LSTM(1, 16, batch_first=True).to(device)
    head = torch.nn.Linear(16, 3).to(device)
    opt = torch.optim.Adam(list(net.parameters()) + list(head.parameters()), lr=0.01)
    for step in range(5001):
        if step in (2600, 4100, 4700):
            opt.param_groups[0]["lr"] *= 0.35
        ids = torch.randint(4000, (64,), device=device)
        pred = head(net(x[ids])[0])
        target = y[ids]
        loss = ((pred - target).square().mean(dim=1) / (0.002 + target.square().mean(dim=1))).mean()
        opt.zero_grad()
        loss.backward()
        opt.step()
        if step % 250 == 0:
            with torch.no_grad():
                out = head(net(x[4000:])[0])
                esr = (out - y[4000:]).square().mean((0, 1)) / y[4000:].square().mean((0, 1))
                print(step, esr.tolist(), flush=True)
    with torch.no_grad():
        _, (h, c) = net(x[:1] * 0)
        export(net, head, h, c)


if __name__ == "__main__":
    main()
