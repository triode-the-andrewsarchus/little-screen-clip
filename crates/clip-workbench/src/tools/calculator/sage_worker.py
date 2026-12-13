"""Persistent Sage sidecar. Accept only structured calculator operations."""
import json
import math
import operator
import sys

import sage.all as sa

OPS = {
    "+": operator.add, "-": operator.sub, "*": operator.mul, "/": operator.truediv,
    "^": operator.pow, "neg": operator.neg, "==": operator.eq,
    "list": lambda *xs: list(xs), "ln": sa.log, "abs": abs, "diff": sa.diff,
    "sign": sa.sgn, "simplify": lambda x: sa.SR(x).simplify_full(),
    "asin": sa.arcsin, "acos": sa.arccos, "atan": sa.arctan,
}
for name in ("sin cos tan sinh cosh tanh arcsin arccos arctan sqrt exp log floor ceil "
             "round factorial binomial gcd lcm sgn min max mean variance factor expand "
             "solve derivative integral integrate N n matrix vector taylor sum product "
             "erf gamma mod").split():
    if hasattr(sa, name):
        OPS[name] = getattr(sa, name)
OPS.update({"min": min, "max": max, "len": len})
METHODS = {"det", "transpose", "inverse", "rref", "rank", "eigenvalues", "trace", "simplify_full"}
CONSTANTS = {"pi": sa.pi, "e": sa.e, "oo": sa.oo, "infinity": sa.oo, "i": sa.I, "I": sa.I}
UNITS = {
    "km": "length.kilometer", "mi": "length.mile", "m": "length.meter",
    "cm": "length.centimeter", "mm": "length.millimeter", "ft": "length.foot",
    "in": "length.inch", "yd": "length.yard", "hr": "time.hour", "h": "time.hour",
    "s": "time.second", "sec": "time.second", "min": "time.minute",
    "kg": "mass.kilogram", "g": "mass.gram", "lb": "mass.pound",
    "L": "volume.liter", "N": "force.newton",
}


def atom(name, quantity):
    if name in CONSTANTS:
        return CONSTANTS[name]
    if quantity and name in ("mph", "kph"):
        return atom("mi" if name == "mph" else "km", True) / atom("hr", True)
    if quantity and name in UNITS:
        family, unit = UNITS[name].split(".")
        return getattr(getattr(sa.units, family), unit)
    if len(name) == 1 and name.isascii() and name.isalpha():
        return sa.SR.var(name)
    if name.isdigit():
        return sa.Integer(name)
    try:
        return sa.RealNumber(name)
    except (TypeError, ValueError):
        raise ValueError(f"Unknown symbol {name}") from None


def evaluate(tree, quantity=False):
    op, children = tree
    if not children:
        return atom(op, quantity)
    if op == "__casette_convert":
        args = [evaluate(item, True) for item in children]
        return args[0].convert(args[1]) if len(args) == 2 else sa.SR(args[0]).simplify_full()
    if op == "limit":
        var, point = children[1][1]
        return sa.limit(evaluate(children[0]), **{str(evaluate(var)): evaluate(point)})
    args = [evaluate(item, quantity) for item in children]
    if op in METHODS and len(args) == 1:
        return getattr(args[0], op)()
    if op in ("integrate", "integral", "nintegrate") and isinstance(args[-1], list):
        args = [args[0], *args[-1]]
    if op == "nintegrate":
        value, error = sa.numerical_integral(args[0], args[2], args[3], eps_abs=1e-10, eps_rel=1e-10)
        if not math.isfinite(error) or error > 1e-8 * max(1, abs(value)):
            raise ValueError("Numerical integration did not converge")
        return value
    if op not in OPS:
        raise ValueError(f"Unsupported operation {op}")
    return OPS[op](*args)


def number(value, variable=None, point=None):
    try:
        if variable is not None:
            value = value.subs({variable: point})
        result = float(value)
        return result if math.isfinite(result) else None
    except (ArithmeticError, ValueError, TypeError, AttributeError):
        return None


def answer(request):
    result = evaluate(request["expr"])
    plain = str(result)
    if len(plain) > 16384:
        raise ValueError("Result is too large")
    value = number(result)
    samples = []
    if value is None and hasattr(result, "subs") and request["points"]:
        variable = sa.SR.var(request["variable"])
        samples = [number(result, variable, p) for p in request["points"]]
    warning = ""
    if plain in ("ind", "und", "NaN", "Infinity", "unsigned_infinity") or "integrate(" in plain:
        warning = "No conclusive result"
    return dict(plain=plain, latex=str(sa.latex(result)), value=value, samples=samples, warning=warning)


for line in sys.stdin:
    try:
        response = answer(json.loads(line))
    except Exception as exc:
        response = {"error": str(exc)[:500] or type(exc).__name__}
    print(json.dumps(response, allow_nan=False), flush=True)
