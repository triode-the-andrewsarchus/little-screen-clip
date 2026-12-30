"""Persistent Sage sidecar. Accept only structured calculator operations."""
import decimal
import json
import math
import operator
import sys

import sage.all as sa
from sage.rings.real_mpfr import RealNumber

OPS = {
    "+": operator.add, "-": operator.sub, "*": operator.mul, "/": operator.truediv,
    "^": operator.pow, "neg": operator.neg, "==": operator.eq,
    "!=": operator.ne, "<": operator.lt, "<=": operator.le, ">": operator.gt, ">=": operator.ge,
    "and": lambda a, b: bool(a) and bool(b),
    "or": lambda a, b: bool(a) or bool(b),
    "not": lambda a: not bool(a),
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
def _safe_extremum(sym_name, py_fn, xs):
    args = xs[0] if len(xs) == 1 and isinstance(xs[0], (list, tuple)) else xs
    if any(hasattr(a, "variables") and a.variables() for a in args) and hasattr(sa, sym_name):
        return getattr(sa, sym_name)(*args)
    return py_fn(args)


def safe_min(*xs):
    return _safe_extremum("min_symbolic", min, xs)


def safe_max(*xs):
    return _safe_extremum("max_symbolic", max, xs)


OPS.update({"min": safe_min, "max": safe_max, "len": len})
MATRIX_METHODS = {"det", "transpose", "inverse", "rref", "rank", "eigenvalues", "trace"}
METHODS = MATRIX_METHODS | {"simplify_full"}
CONSTANTS = {
    "pi": sa.pi, "e": sa.e, "oo": sa.oo, "infinity": sa.oo, "i": sa.I, "I": sa.I,
    "true": True, "false": False,
}
GREEK_VARIABLES = frozenset(
    "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron "
    "rho sigma tau upsilon phi chi psi omega Delta Theta Lambda Xi Sigma Upsilon Phi Psi Omega".split()
)
UNITS = {
    "km": "length.kilometer", "mi": "length.mile", "m": "length.meter",
    "cm": "length.centimeter", "mm": "length.millimeter", "ft": "length.foot",
    "in": "length.inch", "yd": "length.yard", "hr": "time.hour", "h": "time.hour",
    "s": "time.second", "sec": "time.second", "min": "time.minute",
    "kg": "mass.kilogram", "g": "mass.gram", "lb": "mass.pound",
    "L": "volume.liter", "N": "force.newton",
}


def is_variable(name):
    if not name or len(name) > 16 or not name.isascii():
        return False
    i = 0
    while i < len(name) and not name[i].isdigit():
        i += 1
    base, suffix = name[:i], name[i:]
    if suffix and (len(suffix) > 6 or not suffix.isdigit()):
        return False
    valid_base = (len(base) == 1 and "a" <= base <= "z") or base in GREEK_VARIABLES
    return valid_base and name not in CONSTANTS


def is_loop_variable(name):
    return (len(name) == 1 and "a" <= name <= "z") or is_variable(name)


def subst_ast(tree, var_name, value_tree):
    op, children = tree
    if not children:
        return value_tree if op == var_name else tree
    if op in (
        "sum", "product", "indexed_union", "indexed_intersect",
        "indexed_direct_sum", "indexed_tensor_product",
    ) and len(children) == 4 and children[1] == [var_name, []]:
        return [op, [children[0], children[1], subst_ast(children[2], var_name, value_tree), subst_ast(children[3], var_name, value_tree)]]
    if op in ("integrate", "integral", "nintegrate"):
        if len(children) == 2 and children[1] == [var_name, []]:
            return tree
        if len(children) == 4 and children[1] == [var_name, []]:
            return [op, [children[0], children[1], subst_ast(children[2], var_name, value_tree), subst_ast(children[3], var_name, value_tree)]]
        if (
            len(children) == 2
            and children[1][0] == "list"
            and len(children[1][1]) == 3
            and children[1][1][0] == [var_name, []]
        ):
            lst = children[1][1]
            return [op, [children[0], ["list", [lst[0], subst_ast(lst[1], var_name, value_tree), subst_ast(lst[2], var_name, value_tree)]]]]
    if op == "plot" and len(children) == 2 and children[1][0] == "list" and len(children[1][1]) == 3 and children[1][1][0] == [var_name, []]:
        lst = children[1][1]
        return [op, [children[0], ["list", [lst[0], subst_ast(lst[1], var_name, value_tree), subst_ast(lst[2], var_name, value_tree)]]]]
    if op in ("diff", "derivative"):
        if len(children) == 2 and children[1] == [var_name, []]:
            return tree
        if len(children) == 3 and children[1] == [var_name, []]:
            return [op, [children[0], children[1], subst_ast(children[2], var_name, value_tree)]]
    if op == "limit" and len(children) >= 2 and children[1][0] == "==" and len(children[1][1]) == 2 and children[1][1][0] == [var_name, []]:
        eq = children[1][1]
        return [op, [children[0], ["==", [eq[0], subst_ast(eq[1], var_name, value_tree)]], *[subst_ast(c, var_name, value_tree) for c in children[2:]]]]
    if op == "solve" and len(children) == 2 and children[1] == [var_name, []]:
        return tree
    if op in ("taylor", "subst") and len(children) >= 3 and children[1] == [var_name, []]:
        return [op, [children[0], children[1], *(subst_ast(c, var_name, value_tree) for c in children[2:])]]
    return [op, [subst_ast(child, var_name, value_tree) for child in children]]


def collect_vars(tree, out):
    op, children = tree
    if not children:
        if is_variable(op):
            out.add(op)
        return
    for child in children:
        collect_vars(child, out)


def collect_atoms(tree, out):
    op, children = tree
    if not children:
        out.add(op)
        return
    for child in children:
        collect_atoms(child, out)


def pick_safe_loop_var(body_tree, raw_var):
    if raw_var not in ("i", "e"):
        return raw_var
    used = set()
    collect_atoms(body_tree, used)
    for cand in ("k", "j", "m", "n", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z"):
        if cand not in used:
            return cand
    for idx in range(len(used) + 1):
        cand = f"k{idx}"
        if cand not in used:
            return cand


def _bound_realset(rel_op, bound):
    if rel_op == "<":
        return sa.RealSet.open(-sa.oo, bound)
    if rel_op == "<=":
        return sa.RealSet.open_closed(-sa.oo, bound)
    if rel_op == ">":
        return sa.RealSet.open(bound, sa.oo)
    if rel_op == ">=":
        return sa.RealSet.closed_open(bound, sa.oo)
    if rel_op == "==":
        return sa.RealSet.point(bound)
    return sa.RealSet.open(-sa.oo, bound).union(sa.RealSet.open(bound, sa.oo))


def _relational_to_realset(rel, var_sym):
    if not hasattr(rel, "operator"):
        raise ValueError("Irreducible piecewise condition")
    op_map = {
        operator.lt: "<",
        operator.le: "<=",
        operator.gt: ">",
        operator.ge: ">=",
        operator.eq: "==",
        operator.ne: "!=",
    }
    rel_op = op_map.get(rel.operator())
    if rel_op is None:
        raise ValueError(f"Unsupported piecewise relation {rel.operator()}")
    flipped = {"<": ">", "<=": ">=", ">": "<", ">=": "<=", "==": "==", "!=": "!="}
    lhs, rhs = rel.lhs(), rel.rhs()
    if lhs == var_sym and (not hasattr(rhs, "variables") or var_sym not in rhs.variables()):
        return _bound_realset(rel_op, rhs)
    if rhs == var_sym and (not hasattr(lhs, "variables") or var_sym not in lhs.variables()):
        return _bound_realset(flipped[rel_op], lhs)
    raise ValueError("Irreducible piecewise condition")


def cond_to_realset(tree, var_name):
    op, children = tree
    if op == "true" and not children:
        return sa.RealSet(-sa.oo, sa.oo)
    if op == "false" and not children:
        return sa.RealSet()
    if op == "not" and len(children) == 1:
        return sa.RealSet(-sa.oo, sa.oo).difference(cond_to_realset(children[0], var_name))
    if op == "and" and len(children) == 2:
        return cond_to_realset(children[0], var_name).intersection(cond_to_realset(children[1], var_name))
    if op == "or" and len(children) == 2:
        return cond_to_realset(children[0], var_name).union(cond_to_realset(children[1], var_name))
    if op in ("<", "<=", ">", ">=", "==", "!=") and len(children) == 2:
        lhs, rhs = children
        flipped = {"<": ">", "<=": ">=", ">": "<", ">=": "<=", "==": "==", "!=": "!="}
        if lhs == [var_name, []]:
            return _bound_realset(op, evaluate(rhs))
        if rhs == [var_name, []]:
            return _bound_realset(flipped[op], evaluate(lhs))
        var_sym = sa.SR.var(var_name)
        rel = OPS[op](evaluate(lhs), evaluate(rhs))
        solved = sa.solve(rel, var_sym)
        if not isinstance(solved, (list, tuple)):
            raise ValueError("Irreducible piecewise condition")
        acc = sa.RealSet()
        for clause in solved:
            items = clause if isinstance(clause, (list, tuple)) else [clause]
            if not items:
                continue
            part = _relational_to_realset(items[0], var_sym)
            for item in items[1:]:
                part = part.intersection(_relational_to_realset(item, var_sym))
            acc = acc.union(part)
        return acc
    raise ValueError(f"Unsupported piecewise condition {op}")


def eval_piecewise(branches):
    if not branches:
        raise ValueError("Piecewise requires at least one branch")
    free_vars = set()
    for branch in branches:
        if branch[0] != "branch" or len(branch[1]) != 2:
            raise ValueError("Invalid piecewise branch")
        if branch[1][1] != ["otherwise", []]:
            collect_vars(branch[1][1], free_vars)
    if not free_vars:
        for idx, branch in enumerate(branches):
            val_tree, cond_tree = branch[1]
            if cond_tree == ["otherwise", []] and idx + 1 == len(branches):
                return evaluate(val_tree)
            if bool(evaluate(cond_tree)):
                return evaluate(val_tree)
        raise ValueError("No piecewise branch matched")
    if len(free_vars) != 1:
        raise ValueError("Symbolic piecewise supports a single condition variable")
    var_name = next(iter(free_vars))
    var_sym = sa.SR.var(var_name)
    covered = sa.RealSet()
    pieces = []
    for idx, branch in enumerate(branches):
        val_tree, cond_tree = branch[1]
        if cond_tree == ["otherwise", []] and idx + 1 == len(branches):
            domain = sa.RealSet(-sa.oo, sa.oo).difference(covered)
        else:
            domain = cond_to_realset(cond_tree, var_name).difference(covered)
            covered = covered.union(domain)
        if not domain.is_empty():
            pieces.append((domain, evaluate(val_tree)))
    return sa.piecewise(pieces, var=var_sym)


def to_set(val):
    if hasattr(val, "union") and hasattr(val, "intersection"):
        return val
    if isinstance(val, (list, tuple)):
        return sa.Set(val)
    raise ValueError("Set operation requires a set or list")


def to_matrix(val):
    if hasattr(val, "rows"):
        return val
    if isinstance(val, (list, tuple)) and val and all(isinstance(r, (list, tuple)) for r in val):
        return sa.matrix(val)
    if isinstance(val, (list, tuple)):
        return sa.matrix([[x] for x in val])
    raise ValueError("Matrix or vector expected")


def as_exact_int(val):
    if isinstance(val, bool):
        raise ValueError(f"Expected integer bound, got {val}")
    try:
        # A float round trip changes the low bits of integers above 2^53.
        integer = int(val)
        if val == integer:
            return integer
    except (TypeError, ValueError, OverflowError):
        pass
    raise ValueError(f"Expected an integer, got {val}")


def eval_indexed(op, children):
    body, var_tree, lo_tree, hi_tree = children
    if var_tree[1] or not is_loop_variable(var_tree[0]):
        raise ValueError("Expected valid loop variable")
    lo = as_exact_int(evaluate(lo_tree))
    hi = as_exact_int(evaluate(hi_tree))
    limit = 10 if op == "indexed_tensor_product" else 32 if op == "indexed_direct_sum" else 64
    if hi < lo or hi - lo > limit:
        raise ValueError(f"Indexed range {lo}..{hi} is empty or exceeds {limit}")
    items = []
    for k in range(lo, hi + 1):
        index = ["neg", [[str(-k), []]]] if k < 0 else [str(k), []]
        items.append(evaluate(subst_ast(body, var_tree[0], index)))
    if op == "indexed_union":
        acc = to_set(items[0])
        for it in items[1:]:
            acc = acc.union(to_set(it))
        return acc
    if op == "indexed_intersect":
        acc = to_set(items[0])
        for it in items[1:]:
            acc = acc.intersection(to_set(it))
        return acc
    if op == "indexed_direct_sum":
        return eval_direct_sum(items)
    return eval_tensor_product(items)


def eval_direct_sum(args):
    if not args:
        raise ValueError("Direct sum requires at least one operand")
    are_mats = all(hasattr(a, "rows") or (isinstance(a, (list, tuple)) and a and isinstance(a[0], (list, tuple))) for a in args)
    if are_mats:
        return sa.block_diagonal_matrix([to_matrix(a) for a in args])
    out = []
    for a in args:
        if isinstance(a, (list, tuple)):
            out.extend(a)
        elif hasattr(a, "list"):
            out.extend(a.list())
        else:
            raise ValueError("Direct sum expects matrices or vectors")
    return out


def eval_tensor_product(args):
    if not args:
        raise ValueError("Tensor product requires at least one operand")
    acc = to_matrix(args[0])
    for a in args[1:]:
        acc = acc.tensor_product(to_matrix(a))
    return acc


def atom(name, quantity):
    if name in CONSTANTS:
        return CONSTANTS[name]
    if quantity and name in ("mph", "kph"):
        return atom("mi" if name == "mph" else "km", True) / atom("hr", True)
    if quantity and name in UNITS:
        family, unit = UNITS[name].split(".")
        return getattr(getattr(sa.units, family), unit)
    if is_variable(name):
        return sa.SR.var(name)
    if name.isdigit():
        return sa.Integer(name)
    try:
        return sa.RealNumber(name)
    except (TypeError, ValueError):
        raise ValueError(f"Unknown symbol {name}") from None


def eval_ode_node(tree, func_name, ivar_name, y_func, t_sym):
    op, children = tree
    if not children:
        if op == func_name:
            return y_func
        if op == ivar_name:
            return t_sym
        return atom(op, False)
    if op == func_name and len(children) == 1:
        arg = eval_ode_node(children[0], func_name, ivar_name, y_func, t_sym)
        if arg == t_sym:
            return y_func
        return y_func.subs({t_sym: arg})
    if op in ("diff", "derivative") and len(children) in (2, 3):
        target = children[0]
        if target == [func_name, [[ivar_name, []]]] or target == [func_name, []]:
            order = as_exact_int(evaluate(children[2])) if len(children) == 3 else 1
            if order < 1 or order > 8:
                raise ValueError("ODE derivative order must be between 1 and 8")
            return sa.diff(y_func, t_sym, order)
    if op == "prime" and len(children) == 2:
        target = children[0]
        if target == [func_name, [[ivar_name, []]]] or target == [func_name, []]:
            order = as_exact_int(evaluate(children[1]))
            if order < 1 or order > 8:
                raise ValueError("ODE derivative order must be between 1 and 8")
            return sa.diff(y_func, t_sym, order)
    if op == "==" and len(children) == 2:
        lhs = eval_ode_node(children[0], func_name, ivar_name, y_func, t_sym)
        rhs = eval_ode_node(children[1], func_name, ivar_name, y_func, t_sym)
        return lhs == rhs
    args = [eval_ode_node(c, func_name, ivar_name, y_func, t_sym) for c in children]
    if op not in OPS:
        raise ValueError(f"Unsupported operation {op} in ODE")
    return OPS[op](*args)


def parse_ic_entry(ic_tree, func_name):
    if ic_tree[0] != "==" or len(ic_tree[1]) != 2:
        raise ValueError("Initial condition must be an equation like y(0) = 1")
    lhs, rhs = ic_tree[1]
    val = evaluate(rhs)
    if lhs[0] == func_name and len(lhs[1]) == 1:
        return (0, evaluate(lhs[1][0]), val)
    if lhs[0] == "prime" and len(lhs[1]) == 2 and lhs[1][0][0] == func_name and len(lhs[1][0][1]) == 1:
        order = as_exact_int(evaluate(lhs[1][1]))
        return (order, evaluate(lhs[1][0][1][0]), val)
    raise ValueError("Initial condition must be of the form y(t0) = v or y'(t0) = v")


def sage_initial_conditions(entries):
    """Translate a checked IVP or two endpoint values into Sage's flat list."""
    if not entries:
        return None
    points = {point for _, point, _ in entries}
    if len(points) == 1:
        by_order = {order: val for order, _, val in entries}
        if len(by_order) != len(entries):
            raise ValueError("Duplicate initial condition at the same point")
        if set(by_order) != set(range(len(entries))):
            raise ValueError("Sage needs y(t0) followed by consecutive derivatives at t0")
        return [entries[0][1]] + [by_order[k] for k in range(len(entries))]
    if len(entries) == 2 and all(order == 0 for order, _, _ in entries):
        entries.sort(key=lambda e: e[1])
        return [entries[0][1], entries[0][2], entries[1][1], entries[1][2]]
    raise ValueError("Initial conditions must share a point or give two boundary values")


def eval_dsolve(children):
    if len(children) not in (3, 4):
        raise ValueError("dsolve expects (ode, func, ivar[, ics])")
    ode_tree, func_tree, ivar_tree = children[:3]
    if func_tree[1] or not is_variable(func_tree[0]):
        raise ValueError("ODE dependent function must be a valid variable")
    if ivar_tree[1] or not is_variable(ivar_tree[0]):
        raise ValueError("ODE independent variable must be a valid variable")
    func_name, ivar_name = func_tree[0], ivar_tree[0]
    t_sym = sa.SR.var(ivar_name)
    y_func = sa.function(func_name)(t_sym)
    ode_expr = eval_ode_node(ode_tree, func_name, ivar_name, y_func, t_sym)
    ics = None
    if len(children) == 4:
        ic_list = children[3]
        if ic_list[0] != "list":
            raise ValueError("ODE initial conditions must be a list")
        ics = sage_initial_conditions([parse_ic_entry(c, func_name) for c in ic_list[1]])
    return sa.desolve(ode_expr, y_func, ivar=t_sym, ics=ics)


def precision_digits(value):
    """Use the same integer precision range as the Rust workers."""
    return max(1, min(500, as_exact_int(value)))


def evaluate(tree, quantity=False):
    op, children = tree
    if not children and op not in ("list", "set"):
        return atom(op, quantity)
    if op == "__casette_convert":
        args = [evaluate(item, True) for item in children]
        return args[0].convert(args[1]) if len(args) == 2 else sa.SR(args[0]).simplify_full()
    if op == "piecewise":
        return eval_piecewise(children)
    if op in ("indexed_union", "indexed_intersect", "indexed_direct_sum", "indexed_tensor_product") and len(children) == 4:
        return eval_indexed(op, children)
    integral = op in ("integrate", "integral", "nintegrate")
    if integral and len(children) == 2 and children[1][0] == "list":
        children = [children[0], *children[1][1]]
    if (integral or op in ("sum", "product")) and len(children) == 4:
        body_tree, var_tree, lo_tree, hi_tree = children
        if var_tree[1] or not is_loop_variable(var_tree[0]):
            raise ValueError("Expected valid loop variable")
        safe_var = pick_safe_loop_var(tree, var_tree[0])
        if safe_var != var_tree[0]:
            body_tree = subst_ast(body_tree, var_tree[0], [safe_var, []])
        children = [body_tree, [safe_var, []], lo_tree, hi_tree]
    if op == "subst" and len(children) == 3:
        target_tree, var_tree, val_tree = children
        if var_tree[1] or not is_variable(var_tree[0]):
            raise ValueError("Expected a symbolic variable")
        target_val = evaluate(target_tree, quantity)
        val_eval = evaluate(val_tree, quantity)
        var_sym = sa.SR.var(var_tree[0])
        return target_val.subs({var_sym: val_eval}) if hasattr(target_val, "subs") else target_val
    if op == "dsolve":
        return eval_dsolve(children)
    if op == "factorint" and len(children) == 1:
        n = as_exact_int(evaluate(children[0], quantity))
        return sa.factor(sa.Integer(n))
    if op == "perm" and len(children) == 2:
        n = as_exact_int(evaluate(children[0], quantity))
        k = as_exact_int(evaluate(children[1], quantity))
        if k < 0 or k > n:
            raise ValueError("perm requires 0 <= k <= n")
        return sa.falling_factorial(sa.Integer(n), sa.Integer(k))
    if op == "isprime" and len(children) == 1:
        return bool(sa.is_prime(sa.Integer(as_exact_int(evaluate(children[0], quantity)))))
    if op == "nextprime" and len(children) == 1:
        return sa.next_prime(sa.Integer(as_exact_int(evaluate(children[0], quantity))))
    if op == "totient" and len(children) == 1:
        n = as_exact_int(evaluate(children[0], quantity))
        if n <= 0:
            raise ValueError("totient requires n > 0")
        return sa.euler_phi(sa.Integer(n))
    if op == "modpow" and len(children) == 3:
        a = as_exact_int(evaluate(children[0], quantity))
        e = as_exact_int(evaluate(children[1], quantity))
        m = as_exact_int(evaluate(children[2], quantity))
        return sa.power_mod(sa.Integer(a), sa.Integer(e), sa.Integer(m))
    if op == "modinv" and len(children) == 2:
        a = as_exact_int(evaluate(children[0], quantity))
        m = as_exact_int(evaluate(children[1], quantity))
        return sa.inverse_mod(sa.Integer(a), sa.Integer(m))
    if op in ("N", "n") and len(children) in (1, 2):
        val = evaluate(children[0], quantity)
        if len(children) == 2:
            return sa.N(val, digits=precision_digits(evaluate(children[1], quantity)))
        return sa.N(val)
    if op in ("bitand", "bitor", "bitxor") and len(children) == 2:
        a = as_exact_int(evaluate(children[0], quantity))
        b = as_exact_int(evaluate(children[1], quantity))
        return sa.Integer(a & b if op == "bitand" else a | b if op == "bitor" else a ^ b)
    if op == "bitnot" and len(children) == 1:
        a = as_exact_int(evaluate(children[0], quantity))
        return sa.Integer(~a)
    if op in ("shl", "shr") and len(children) == 2:
        a = as_exact_int(evaluate(children[0], quantity))
        n = as_exact_int(evaluate(children[1], quantity))
        if n < 0 or n > 4096:
            raise ValueError("Bit shift count must be between 0 and 4096")
        return sa.Integer(a << n if op == "shl" else a >> n)
    if op == "limit":
        if len(children) not in (2, 3):
            raise ValueError("limit expects 2 or 3 arguments")
        if children[1][0] != "==" or len(children[1][1]) != 2:
            raise ValueError("limit expects var == point")
        var, point = children[1][1]
        if var[1] or not is_loop_variable(var[0]):
            raise ValueError("Expected valid limit variable")
        safe_var = pick_safe_loop_var(tree, var[0])
        body_tree = subst_ast(children[0], var[0], [safe_var, []]) if safe_var != var[0] else children[0]
        if len(children) == 3:
            if children[2][1] or children[2][0] not in ("+", "-"):
                raise ValueError("Unsupported limit direction")
            return sa.limit(evaluate(body_tree, quantity), **{safe_var: evaluate(point, quantity)}, dir=children[2][0])
        return sa.limit(evaluate(body_tree, quantity), **{safe_var: evaluate(point, quantity)})
    if (integral and len(children) == 2) or (op in ("diff", "derivative") and len(children) in (2, 3)):
        if not children[1][1] and not is_variable(children[1][0]):
            raise ValueError("Expected a symbolic variable")
    args = [evaluate(item, quantity) for item in children]
    if op == "nthroot":
        return sa.real_nth_root(*args)
    if op == "set":
        return sa.Set(args)
    if op == "union":
        acc = to_set(args[0])
        for it in args[1:]:
            acc = acc.union(to_set(it))
        return acc
    if op == "intersect":
        acc = to_set(args[0])
        for it in args[1:]:
            acc = acc.intersection(to_set(it))
        return acc
    if op == "set_diff" and len(args) == 2:
        return to_set(args[0]).difference(to_set(args[1]))
    if op == "direct_sum":
        return eval_direct_sum(args)
    if op == "tensor_product":
        return eval_tensor_product(args)
    if op in METHODS and len(args) == 1:
        target = to_matrix(args[0]) if op in MATRIX_METHODS and isinstance(args[0], (list, tuple)) else args[0]
        return getattr(target, op)()
    if op == "nintegrate":
        if len(args) != 4:
            raise ValueError("Numerical integration requires lower and upper bounds")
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


def decimal_components(item):
    """Normalize Sage containers without flattening matrices or solution groups."""
    if isinstance(item, (list, tuple)):
        return item
    if hasattr(item, "rows"):
        return [list(row) for row in item.rows()]
    if hasattr(item, "is_vector") and item.is_vector():
        return item.list()
    return None


def decimal_text(value):
    """Walk nested solution sets in display order with a bounded output size."""
    pending = [value]
    chunks = []
    remaining = 16384
    while pending:
        item = pending.pop()
        parts = decimal_components(item)
        if parts is None:
            text = item if isinstance(item, str) else decimal_scalar(item)
        else:
            pending.append("]")
            for index in reversed(range(len(parts))):
                pending.append(parts[index])
                if index:
                    pending.append(", ")
            text = "["
        remaining -= len(text)
        if remaining < 0:
            raise ValueError("Decimal output is too large")
        chunks.append(text)
    return "".join(chunks)


def decimal_scalar(value):
    if hasattr(value, "is_relational") and value.is_relational():
        if value.operator() != operator.eq:
            raise ValueError("Not an equality")
        return f"{value.lhs()} = {decimal_number(value.rhs())}"
    return decimal_number(value)


def decimal_number(value):
    real = number(value)
    if real is not None:
        return f"{real:.13g}"
    # Evaluate real and imaginary parts separately to preserve exact zero.
    z = sa.SR(value)
    re, im = number(z.real_part()), number(z.imag_part())
    if re is None or im is None:
        raise ValueError("Not a closed numeric value")
    if re == 0:
        return f"{im:.13g}i"
    return f"{re:.13g} {im:+.13g}i"


def approximate(result, expr):
    try:
        if expr[0] == "__casette_convert" and len(expr[1]) == 2:
            unit = evaluate(expr[1][1], True)
            return f"{decimal_text(result / unit)} {unit}"
        return decimal_text(result)
    except Exception:
        # An unavailable approximation must not discard an exact answer.
        return None


def precision_answer(value, digits):
    # Keep exact decimal ties on the right side of a rounding boundary.
    # Converting 107/40 to a binary float first can turn 2.675 into 2.67.
    ctx = decimal.Context(prec=digits, rounding=decimal.ROUND_HALF_UP,
                          Emin=decimal.MIN_EMIN, Emax=decimal.MAX_EMAX)
    if isinstance(value, (sa.Integer, sa.Rational)):
        num, den = value.numerator(), value.denominator()
        # Avoid materializing decimal copies of unbounded computed integers.
        if max(num.nbits(), den.nbits()) <= 16384:
            return precision_output(ctx.divide(int(num), int(den)))
    try:
        result = sa.N(value, digits=digits + 32)
    except (ArithmeticError, TypeError, ValueError):
        # Inexact inputs may not have enough extra digits.
        return None
    if not isinstance(result, RealNumber) or result.is_NaN() or result.is_infinity():
        return None
    return precision_output(ctx.create_decimal(result.str(digits=digits + 24)))


def precision_output(rounded):
    plain = str(rounded).lower().replace("e+", "e")
    mantissa, _, exponent = plain.partition("e")
    latex = mantissa + (r"\times 10^{" + exponent + "}" if exponent else "")
    numeric = number(plain)
    if numeric == 0 and rounded:
        numeric = None
    return dict(plain=plain, latex=latex, value=numeric, approximation=plain)


def answer(request):
    tree = request["expr"]
    is_high_prec = tree[0] in ("N", "n") and len(tree[1]) == 2
    if is_high_prec:
        val = evaluate(tree[1][0])
        digits = precision_digits(evaluate(tree[1][1]))
        formatted = precision_answer(val, digits)
        if formatted is not None:
            return formatted
        result = sa.N(val, digits=digits)
    else:
        result = evaluate(tree)
    if tree[0] == "==" and len(tree[1]) == 2:
        free_vars = set()
        collect_vars(tree, free_vars)
        if not free_vars:
            result = bool(result)
    return format_answer(request, result, is_high_prec)


def format_answer(request, result, is_high_prec):
    plain = str(result)
    if len(plain) > 16384:
        raise ValueError("Result is too large")
    value = number(result)
    samples = []
    if value is None and hasattr(result, "subs") and request["points"] and is_variable(request["variable"]):
        variable = sa.SR.var(request["variable"])
        samples = [number(result, variable, p) for p in request["points"]]
    warning = ""
    if plain in ("ind", "und", "NaN", "Infinity", "+Infinity", "-Infinity", "unsigned_infinity") or any(
        head in plain for head in ("integrate(", "limit(", "desolve(")
    ):
        warning = "No conclusive result"
    decimal = plain if is_high_prec and not warning else (approximate(result, request["expr"]) if value is None and not warning else None)
    return dict(plain=plain, latex=str(sa.latex(result)), value=value, samples=samples,
                warning=warning, approximation=decimal)


if "--ready" in sys.argv:
    print("ready", flush=True)

for line in sys.stdin:
    try:
        response = answer(json.loads(line))
    except Exception as exc:
        response = {"error": str(exc)[:500] or type(exc).__name__}
    print(json.dumps(response, allow_nan=False), flush=True)
