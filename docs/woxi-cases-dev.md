# Woxi calculation results

[Evaluation and method](woxi-evaluation-dev.md) · 13 December 2026

The reference for each antiderivative is its expected derivative. For all other cases the reference is the expected result. Each row shows the result text returned by the engine. The status also considers diagnostics. A correct divergence diagnostic counts as a pass even if the expression stays unevaluated.

## Antiderivatives

| ID | Input | Reference | Cassette September | 0.5.0 | December main |
|---|---|---|---|---|---|
| 1 | `Integrate[1,x]` | `1` | pass `x` | pass `x` | pass `x` |
| 2 | `Integrate[x,x]` | `x` | pass `x^2/2` | pass `x^2/2` | pass `x^2/2` |
| 3 | `Integrate[x^2,x]` | `x^2` | pass `x^3/3` | pass `x^3/3` | pass `x^3/3` |
| 4 | `Integrate[3*x^2-2*x+7,x]` | `3*x^2-2*x+7` | pass `7*x - x^2 + x^3` | pass `7*x - x^2 + x^3` | pass `7*x - x^2 + x^3` |
| 5 | `Integrate[x^(-3),x]` | `x^(-3)` | pass `-1/2*1/x^2` | pass `-1/2*1/x^2` | pass `-1/2*1/x^2` |
| 6 | `Integrate[Sqrt[x],x]` | `Sqrt[x]` | pass `(2*x^(3/2))/3` | pass `(2*x^(3/2))/3` | pass `(2*x^(3/2))/3` |
| 7 | `Integrate[1/Sqrt[x],x]` | `1/Sqrt[x]` | pass `2*Sqrt[x]` | pass `2*Sqrt[x]` | pass `2*Sqrt[x]` |
| 8 | `Integrate[1/x,x]` | `1/x` | pass `Log[x]` | pass `Log[x]` | pass `Log[x]` |
| 9 | `Integrate[1/(2*x+3),x]` | `1/(2*x+3)` | unsolved `Integrate[(3 + 2*x)^(-1), x]` | pass `Log[3 + 2*x]/2` | pass `Log[3 + 2*x]/2` |
| 10 | `Integrate[1/(1-2*x),x]` | `1/(1-2*x)` | unsolved `Integrate[(1 - 2*x)^(-1), x]` | pass `-1/2*Log[1 - 2*x]` | pass `-1/2*Log[1 - 2*x]` |
| 11 | `Integrate[1/(1-x^2),x]` | `1/(1-x^2)` | pass `-1/2*Log[-1 + x] + Log[1 + x]/2` | pass `-1/2*Log[1 - x] + Log[1 + x]/2` | pass `-1/2*Log[1 - x] + Log[1 + x]/2` |
| 12 | `Integrate[1/(x^2-1),x]` | `1/(x^2-1)` | pass `Log[-1 + x]/2 - Log[1 + x]/2` | pass `Log[1 - x]/2 - Log[1 + x]/2` | pass `Log[1 - x]/2 - Log[1 + x]/2` |
| 13 | `Integrate[1/(1+x^2),x]` | `1/(1+x^2)` | pass `ArcTan[x]` | pass `ArcTan[x]` | pass `ArcTan[x]` |
| 14 | `Integrate[1/(4+x^2),x]` | `1/(4+x^2)` | pass `ArcTan[x/2]/2` | pass `ArcTan[x/2]/2` | pass `ArcTan[x/2]/2` |
| 15 | `Integrate[x/(1+x^2),x]` | `x/(1+x^2)` | pass `Log[1 + x^2]/2` | pass `Log[1 + x^2]/2` | pass `Log[1 + x^2]/2` |
| 16 | `Integrate[1/(x*(x+1)),x]` | `1/(x*(x+1))` | pass `Log[x] - Log[1 + x]` | pass `Log[x] - Log[1 + x]` | pass `Log[x] - Log[1 + x]` |
| 17 | `Integrate[1/(x*(1+x)*(3+2*x)),x]` | `1/(x*(1+x)*(3+2*x))` | wrong `Log[x]/3 - Log[1 + x]` | pass `Log[x]/3 - Log[1 + x] + (2*Log[3 + 2*x])/3` | pass `Log[x]/3 - Log[1 + x] + (2*Log[3 + 2*x])/3` |
| 18 | `Integrate[1/(x^2*(1+x)*(3+2*x)),x]` | `1/(x^2*(1+x)*(3+2*x))` | unsolved `Integrate[1/(x^2*(1 + x)*(3 + 2*x)), x]` | pass `-1/3*1/x - (5*Log[x])/9 + Log[1 + x] - (4*Log[3 + 2*x])/9` | pass `-1/3*1/x - (5*Log[x])/9 + Log[1 + x] - (4*Log[3 + 2*x])/9` |
| 19 | `Integrate[1/((x-1)*(2*x-1)*x),x]` | `1/((x-1)*(2*x-1)*x)` | wrong `Log[1 - x] + Log[x]` | pass `-2*Log[1 - 2*x] + Log[1 - x] + Log[x]` | pass `-2*Log[1 - 2*x] + Log[1 - x] + Log[x]` |
| 20 | `Integrate[1/((1+2*x)*(1+x^2)),x]` | `1/((1+2*x)*(1+x^2))` | unsolved `Integrate[1/((1 + x^2)*(1 + 2*x)), x]` | pass `ArcTan[x]/5 + (2*Log[1 + 2*x])/5 - Log[1 + x^2]/5` | pass `ArcTan[x]/5 + (2*Log[1 + 2*x])/5 - Log[1 + x^2]/5` |
| 21 | `Integrate[1/((x+1)*(x+2)*(2*x+3)*(x^2+1)),x]` | `1/((x+1)*(x+2)*(2*x+3)*(x^2+1))` | unsolved `Integrate[1/((1 + x)*(2 + x)*(1 + x^2)*(3 + 2*x)), x]` | pass `(-3*ArcTan[x])/130 + Log[1 + x]/2 + Log[2 + x]/5 - (8*Log[3 + 2*x])/13 - (11*Log[1 + x^2])/260` | pass `(-3*ArcTan[x])/130 + Log[1 + x]/2 + Log[2 + x]/5 - (8*Log[3 + 2*x])/13 - (11*Log[1 + x^2])/260` |
| 22 | `Integrate[1/(x^2+2*x+1),x]` | `1/(x^2+2*x+1)` | pass `-(1 + x)^(-1)` | pass `-(1 + x)^(-1)` | pass `-(1 + x)^(-1)` |
| 23 | `Integrate[1/(1+x^2)^2,x]` | `1/(1+x^2)^2` | unsolved `Integrate[(1 + x^2)^(-2), x]` | pass `x/(2*(1 + x^2)) + ArcTan[x]/2` | pass `x/(2*(1 + x^2)) + ArcTan[x]/2` |
| 24 | `Integrate[1/(x^2*Sqrt[4+x^2]),x]` | `1/(x^2*Sqrt[4+x^2])` | unsolved `Integrate[1/(x^2*Sqrt[4 + x^2]), x]` | pass `-1/4*Sqrt[4 + x^2]/x` | pass `-1/4*Sqrt[4 + x^2]/x` |
| 25 | `Integrate[x^2/Sqrt[1+x^2],x]` | `x^2/Sqrt[1+x^2]` | unsolved `Integrate[x^2/Sqrt[1 + x^2], x]` | pass `(x*Sqrt[1 + x^2])/2 - ArcSinh[x]/2` | pass `(x*Sqrt[1 + x^2])/2 - ArcSinh[x]/2` |
| 26 | `Integrate[1/Sqrt[1-x^2],x]` | `1/Sqrt[1-x^2]` | pass `ArcSin[x]` | pass `ArcSin[x]` | pass `ArcSin[x]` |
| 27 | `Integrate[Sqrt[1-x^2],x]` | `Sqrt[1-x^2]` | unsolved `Integrate[Sqrt[1 - x^2], x]` | pass `(x*Sqrt[1 - x^2])/2 + ArcTan[x/Sqrt[1 - x^2]]/2` | pass `(x*Sqrt[1 - x^2])/2 + ArcTan[x/Sqrt[1 - x^2]]/2` |
| 28 | `Integrate[x*Sqrt[1+x^2],x]` | `x*Sqrt[1+x^2]` | pass `(1 + x^2)^(3/2)/3` | pass `(1 + x^2)^(3/2)/3` | pass `(1 + x^2)^(3/2)/3` |
| 29 | `Integrate[1/Sqrt[1+x^2],x]` | `1/Sqrt[1+x^2]` | pass `ArcSinh[x]` | pass `ArcSinh[x]` | pass `ArcSinh[x]` |
| 30 | `Integrate[Exp[x],x]` | `Exp[x]` | pass `E^x` | pass `E^x` | pass `E^x` |
| 31 | `Integrate[Exp[2*x+1],x]` | `Exp[2*x+1]` | pass `E^(1 + 2*x)/2` | pass `E^(1 + 2*x)/2` | pass `E^(1 + 2*x)/2` |
| 32 | `Integrate[x*Exp[x],x]` | `x*Exp[x]` | pass `E^x*(-1 + x)` | pass `E^x*(-1 + x)` | pass `E^x*(-1 + x)` |
| 33 | `Integrate[x^2*Exp[x],x]` | `x^2*Exp[x]` | pass `E^x*(2 - 2*x + x^2)` | pass `E^x*(2 - 2*x + x^2)` | pass `E^x*(2 - 2*x + x^2)` |
| 34 | `Integrate[x*Exp[-x^2],x]` | `x*Exp[-x^2]` | pass `-1/2*1/E^x^2` | pass `-1/2*1/E^x^2` | pass `-1/2*1/E^x^2` |
| 35 | `Integrate[Exp[-x^2],x]` | `Exp[-x^2]` | pass `(Sqrt[Pi]*Erf[x])/2` | pass `(Sqrt[Pi]*Erf[x])/2` | pass `(Sqrt[Pi]*Erf[x])/2` |
| 36 | `Integrate[Log[x],x]` | `Log[x]` | pass `x*(-1 + Log[x])` | pass `x*(-1 + Log[x])` | pass `x*(-1 + Log[x])` |
| 37 | `Integrate[x*Log[x],x]` | `x*Log[x]` | pass `(x^2*(-1 + 2*Log[x]))/4` | pass `(x^2*(-1 + 2*Log[x]))/4` | pass `(x^2*(-1 + 2*Log[x]))/4` |
| 38 | `Integrate[Log[x]/x,x]` | `Log[x]/x` | pass `Log[x]^2/2` | pass `Log[x]^2/2` | pass `Log[x]^2/2` |
| 39 | `Integrate[1/(x*Log[x]),x]` | `1/(x*Log[x])` | pass `Log[Log[x]]` | pass `Log[Log[x]]` | pass `Log[Log[x]]` |
| 40 | `Integrate[Sin[x],x]` | `Sin[x]` | pass `-Cos[x]` | pass `-Cos[x]` | pass `-Cos[x]` |
| 41 | `Integrate[Cos[x],x]` | `Cos[x]` | pass `Sin[x]` | pass `Sin[x]` | pass `Sin[x]` |
| 42 | `Integrate[Tan[x],x]` | `Tan[x]` | pass `-Log[Cos[x]]` | pass `-Log[Cos[x]]` | pass `-Log[Cos[x]]` |
| 43 | `Integrate[Sin[3*x+2],x]` | `Sin[3*x+2]` | pass `-1/3*Cos[2 + 3*x]` | pass `-1/3*Cos[2 + 3*x]` | pass `-1/3*Cos[2 + 3*x]` |
| 44 | `Integrate[Cos[2*x-1],x]` | `Cos[2*x-1]` | pass `-1/2*Sin[1 - 2*x]` | pass `-1/2*Sin[1 - 2*x]` | pass `-1/2*Sin[1 - 2*x]` |
| 45 | `Integrate[Sin[x]^2,x]` | `Sin[x]^2` | pass `x/2 - Sin[2*x]/4` | pass `x/2 - Sin[2*x]/4` | pass `x/2 - Sin[2*x]/4` |
| 46 | `Integrate[Cos[x]^2,x]` | `Cos[x]^2` | pass `x/2 + Sin[2*x]/4` | pass `x/2 + Sin[2*x]/4` | pass `x/2 + Sin[2*x]/4` |
| 47 | `Integrate[Sin[x]*Cos[x],x]` | `Sin[x]*Cos[x]` | pass `-1/2*Cos[x]^2` | pass `-1/2*Cos[x]^2` | pass `-1/2*Cos[x]^2` |
| 48 | `Integrate[1/Cos[x]^2,x]` | `1/Cos[x]^2` | pass `Tan[x]` | pass `Tan[x]` | pass `Tan[x]` |
| 49 | `Integrate[x*Sin[x],x]` | `x*Sin[x]` | pass `-(x*Cos[x]) + Sin[x]` | pass `-(x*Cos[x]) + Sin[x]` | pass `-(x*Cos[x]) + Sin[x]` |
| 50 | `Integrate[x*Cos[x],x]` | `x*Cos[x]` | pass `Cos[x] + x*Sin[x]` | pass `Cos[x] + x*Sin[x]` | pass `Cos[x] + x*Sin[x]` |
| 51 | `Integrate[Exp[x]*Sin[x],x]` | `Exp[x]*Sin[x]` | pass `(E^x*(-Cos[x] + Sin[x]))/2` | pass `(E^x*(-Cos[x] + Sin[x]))/2` | pass `(E^x*(-Cos[x] + Sin[x]))/2` |
| 52 | `Integrate[Sin[x]/x,x]` | `Sin[x]/x` | pass `SinIntegral[x]` | pass `SinIntegral[x]` | pass `SinIntegral[x]` |
| 53 | `Integrate[Sin[x^2],x]` | `Sin[x^2]` | pass `Sqrt[Pi/2]*FresnelS[Sqrt[2/Pi]*x]` | pass `Sqrt[Pi/2]*FresnelS[Sqrt[2/Pi]*x]` | pass `Sqrt[Pi/2]*FresnelS[Sqrt[2/Pi]*x]` |
| 54 | `Integrate[ArcTan[x],x]` | `ArcTan[x]` | pass `x*ArcTan[x] - Log[1 + x^2]/2` | pass `x*ArcTan[x] - Log[1 + x^2]/2` | pass `x*ArcTan[x] - Log[1 + x^2]/2` |
| 55 | `Integrate[Sinh[x],x]` | `Sinh[x]` | pass `Cosh[x]` | pass `Cosh[x]` | pass `Cosh[x]` |
| 56 | `Integrate[Cosh[x],x]` | `Cosh[x]` | pass `Sinh[x]` | pass `Sinh[x]` | pass `Sinh[x]` |
| 57 | `Integrate[Abs[x],x]` | `Abs[x]` | unsolved `Integrate[Abs[x], x]` | unsolved `Integrate[Abs[x], x]` | unsolved `Integrate[Abs[x], x]` |
| 58 | `Integrate[Abs[2*x-1],x]` | `Abs[2*x-1]` | unsolved `Integrate[Abs[-1 + 2*x], x]` | unsolved `Integrate[Abs[-1 + 2*x], x]` | unsolved `Integrate[Abs[-1 + 2*x], x]` |
| 59 | `Integrate[1/(1+Exp[x]),x]` | `1/(1+Exp[x])` | unsolved `Integrate[(1 + E^x)^(-1), x]` | pass `x - Log[1 + E^x]` | pass `x - Log[1 + E^x]` |
| 60 | `Integrate[2*x/(x^2+3*x+2),x]` | `2*x/(x^2+3*x+2)` | pass `2*(-Log[1 + x] + 2*Log[2 + x])` | pass `2*(-Log[1 + x] + 2*Log[2 + x])` | pass `2*(-Log[1 + x] + 2*Log[2 + x])` |
| 61 | `Integrate[1/((x+4)*(2*x+(-3))),x]` | `1/((x+4)*(2*x+(-3)))` | pass `Log[-3 + 2*x]/11 - Log[4 + x]/11` | pass `Log[3 - 2*x]/11 - Log[4 + x]/11` | pass `Log[3 - 2*x]/11 - Log[4 + x]/11` |
| 62 | `Integrate[1/((x+4)*(2*x+(-1))),x]` | `1/((x+4)*(2*x+(-1)))` | pass `Log[-1 + 2*x]/9 - Log[4 + x]/9` | pass `Log[1 - 2*x]/9 - Log[4 + x]/9` | pass `Log[1 - 2*x]/9 - Log[4 + x]/9` |
| 63 | `Integrate[1/((x+4)*(2*x+(1))),x]` | `1/((x+4)*(2*x+(1)))` | pass `-1/7*Log[4 + x] + Log[1 + 2*x]/7` | pass `-1/7*Log[4 + x] + Log[1 + 2*x]/7` | pass `-1/7*Log[4 + x] + Log[1 + 2*x]/7` |
| 64 | `Integrate[1/((x+4)*(2*x+(2))),x]` | `1/((x+4)*(2*x+(2)))` | pass `Log[1 + x]/6 - Log[4 + x]/6` | pass `Log[1 + x]/6 - Log[4 + x]/6` | pass `Log[1 + x]/6 - Log[4 + x]/6` |
| 65 | `Integrate[1/((x+4)*(3*x+(-3))),x]` | `1/((x+4)*(3*x+(-3)))` | pass `Log[-1 + x]/15 - Log[4 + x]/15` | pass `Log[1 - x]/15 - Log[4 + x]/15` | pass `Log[1 - x]/15 - Log[4 + x]/15` |
| 66 | `Integrate[1/((x+4)*(3*x+(-1))),x]` | `1/((x+4)*(3*x+(-1)))` | pass `Log[-1 + 3*x]/13 - Log[4 + x]/13` | pass `Log[1 - 3*x]/13 - Log[4 + x]/13` | pass `Log[1 - 3*x]/13 - Log[4 + x]/13` |
| 67 | `Integrate[1/((x+4)*(3*x+(1))),x]` | `1/((x+4)*(3*x+(1)))` | pass `-1/11*Log[4 + x] + Log[1 + 3*x]/11` | pass `-1/11*Log[4 + x] + Log[1 + 3*x]/11` | pass `-1/11*Log[4 + x] + Log[1 + 3*x]/11` |
| 68 | `Integrate[1/((x+4)*(3*x+(2))),x]` | `1/((x+4)*(3*x+(2)))` | pass `-1/10*Log[4 + x] + Log[2 + 3*x]/10` | pass `-1/10*Log[4 + x] + Log[2 + 3*x]/10` | pass `-1/10*Log[4 + x] + Log[2 + 3*x]/10` |
| 69 | `Integrate[1/((x+4)*(5*x+(-3))),x]` | `1/((x+4)*(5*x+(-3)))` | pass `Log[-3 + 5*x]/23 - Log[4 + x]/23` | pass `Log[3 - 5*x]/23 - Log[4 + x]/23` | pass `Log[3 - 5*x]/23 - Log[4 + x]/23` |
| 70 | `Integrate[1/((x+4)*(5*x+(-1))),x]` | `1/((x+4)*(5*x+(-1)))` | pass `Log[-1 + 5*x]/21 - Log[4 + x]/21` | pass `Log[1 - 5*x]/21 - Log[4 + x]/21` | pass `Log[1 - 5*x]/21 - Log[4 + x]/21` |
| 71 | `Integrate[1/((x+4)*(5*x+(1))),x]` | `1/((x+4)*(5*x+(1)))` | pass `-1/19*Log[4 + x] + Log[1 + 5*x]/19` | pass `-1/19*Log[4 + x] + Log[1 + 5*x]/19` | pass `-1/19*Log[4 + x] + Log[1 + 5*x]/19` |
| 72 | `Integrate[1/((x+4)*(5*x+(2))),x]` | `1/((x+4)*(5*x+(2)))` | pass `-1/18*Log[4 + x] + Log[2 + 5*x]/18` | pass `-1/18*Log[4 + x] + Log[2 + 5*x]/18` | pass `-1/18*Log[4 + x] + Log[2 + 5*x]/18` |
| 73 | `Integrate[1/((x+4)*(7*x+(-3))),x]` | `1/((x+4)*(7*x+(-3)))` | pass `Log[-3 + 7*x]/31 - Log[4 + x]/31` | pass `Log[3 - 7*x]/31 - Log[4 + x]/31` | pass `Log[3 - 7*x]/31 - Log[4 + x]/31` |
| 74 | `Integrate[1/((x+4)*(7*x+(-1))),x]` | `1/((x+4)*(7*x+(-1)))` | pass `Log[-1 + 7*x]/29 - Log[4 + x]/29` | pass `Log[1 - 7*x]/29 - Log[4 + x]/29` | pass `Log[1 - 7*x]/29 - Log[4 + x]/29` |
| 75 | `Integrate[1/((x+4)*(7*x+(1))),x]` | `1/((x+4)*(7*x+(1)))` | pass `-1/27*Log[4 + x] + Log[1 + 7*x]/27` | pass `-1/27*Log[4 + x] + Log[1 + 7*x]/27` | pass `-1/27*Log[4 + x] + Log[1 + 7*x]/27` |
| 76 | `Integrate[1/((x+4)*(7*x+(2))),x]` | `1/((x+4)*(7*x+(2)))` | pass `-1/26*Log[4 + x] + Log[2 + 7*x]/26` | pass `-1/26*Log[4 + x] + Log[2 + 7*x]/26` | pass `-1/26*Log[4 + x] + Log[2 + 7*x]/26` |

## Definite integrals

| ID | Input | Reference | Cassette September | 0.5.0 | December main |
|---|---|---|---|---|---|
| 77 | `Integrate[x^2,{x,0,1}]` | `1/3` | pass `1/3` | pass `1/3` | pass `1/3` |
| 78 | `Integrate[x^3,{x,-1,2}]` | `15/4` | pass `15/4` | pass `15/4` | pass `15/4` |
| 79 | `Integrate[Sin[x],{x,0,Pi}]` | `2` | pass `2` | pass `2` | pass `2` |
| 80 | `Integrate[Cos[x],{x,0,Pi/2}]` | `1` | pass `1` | pass `1` | pass `1` |
| 81 | `Integrate[Sin[x]^2,{x,0,Pi}]` | `Pi/2` | pass `Pi/2` | pass `Pi/2` | pass `Pi/2` |
| 82 | `Integrate[Abs[x],{x,-2,1}]` | `5/2` | pass `5/2` | pass `5/2` | pass `5/2` |
| 83 | `Integrate[Abs[2*x-1],{x,0,2}]` | `5/2` | pass `5/2` | pass `5/2` | pass `5/2` |
| 84 | `Integrate[Sqrt[1-x^2],{x,-1,1}]` | `Pi/2` | pass `Pi/2` | pass `Pi/2` | pass `Pi/2` |
| 85 | `Integrate[1/(1+x^2),{x,0,1}]` | `Pi/4` | pass `Pi/4` | pass `Pi/4` | pass `Pi/4` |
| 86 | `Integrate[1/(1-x^2),{x,0,1/2}]` | `Log[3]/2` | pass `(-I*Pi + Log[2])/2 + I/2*Pi + Log[3/2]/2` | pass `Log[3/2]/2 + Log[2]/2` | pass `Log[3/2]/2 + Log[2]/2` |
| 87 | `Integrate[1/(x^2*Sqrt[4+x^2]),{x,1,2}]` | `(Sqrt[5]-Sqrt[2])/4` | unsolved `Integrate[1/(x^2*Sqrt[4 + x^2]), {x, 1, 2}]` | pass `-1/2*1/Sqrt[2] + Sqrt[5]/4` | pass `-1/2*1/Sqrt[2] + Sqrt[5]/4` |
| 88 | `Integrate[1/x,{x,1,E}]` | `1` | pass `1` | pass `1` | pass `1` |
| 89 | `Integrate[Log[x],{x,0,1}]` | `-1` | indeterminate `Indeterminate` | pass `-1` | pass `-1` |
| 90 | `Integrate[1/Sqrt[x],{x,0,1}]` | `2` | pass `2` | pass `2` | pass `2` |
| 91 | `Integrate[1/Sqrt[1-x^2],{x,-1,1}]` | `Pi` | pass `Pi` | pass `Pi` | pass `Pi` |
| 92 | `Integrate[Exp[-x],{x,0,Infinity}]` | `1` | pass `1` | pass `1` | pass `1` |
| 93 | `Integrate[Exp[-x^2],{x,-Infinity,Infinity}]` | `Sqrt[Pi]` | pass `Sqrt[Pi]` | pass `Sqrt[Pi]` | pass `Sqrt[Pi]` |
| 94 | `Integrate[1/(1+x^2),{x,-Infinity,Infinity}]` | `Pi` | pass `Pi` | pass `Pi` | pass `Pi` |
| 95 | `Integrate[Sin[x]/x,{x,0,Infinity}]` | `Pi/2` | pass `Pi/2` | pass `Pi/2` | pass `Pi/2` |
| 96 | `Integrate[x*Exp[-x],{x,0,Infinity}]` | `1` | pass `1` | pass `1` | pass `1` |
| 97 | `Integrate[Floor[x],{x,0,3}]` | `3` | unsolved `Integrate[Floor[x], {x, 0, 3}]` | unsolved `Integrate[Floor[x], {x, 0, 3}]` | unsolved `Integrate[Floor[x], {x, 0, 3}]` |
| 98 | `Integrate[Sign[x],{x,-2,3}]` | `1` | unsolved `Integrate[Sign[x], {x, -2, 3}]` | unsolved `Integrate[Sign[x], {x, -2, 3}]` | pass `1` |
| 99 | `Integrate[1/x,{x,-1,1}]` | `divergent` | wrong `-I*Pi` | pass `Integrate[x^(-1), {x, -1, 1}]` | pass `Integrate[x^(-1), {x, -1, 1}]` |
| 100 | `Integrate[1/x^2,{x,-1,1}]` | `positive infinity` | wrong `-2` | pass `Integrate[x^(-2), {x, -1, 1}]` | pass `Integrate[x^(-2), {x, -1, 1}]` |
| 101 | `Integrate[1/(x-1)^2,{x,0,2}]` | `positive infinity` | wrong `-2` | pass `Integrate[(-1 + x)^(-2), {x, 0, 2}]` | pass `Integrate[(-1 + x)^(-2), {x, 0, 2}]` |
| 102 | `Integrate[1/(x-1),{x,0,3}]` | `divergent` | wrong `I*Pi + Log[2]` | pass `Integrate[(-1 + x)^(-1), {x, 0, 3}]` | pass `Integrate[(-1 + x)^(-1), {x, 0, 3}]` |
| 103 | `Integrate[1/x,{x,0,1}]` | `positive infinity` | pass `Infinity` | pass `Integrate[x^(-1), {x, 0, 1}]` | pass `Integrate[x^(-1), {x, 0, 1}]` |
| 104 | `Integrate[1/Sqrt[x],{x,1,Infinity}]` | `positive infinity` | unsolved `Integrate[1/Sqrt[x], {x, 1, Infinity}]` | pass `Integrate[1/Sqrt[x], {x, 1, Infinity}]` | pass `Integrate[1/Sqrt[x], {x, 1, Infinity}]` |

## Numerical integrals

| ID | Input | Reference | Cassette September | 0.5.0 | December main |
|---|---|---|---|---|---|
| 105 | `NIntegrate[Sin[x],{x,0,Pi}]` | `2` | pass `2.` | pass `2.` | pass `2.` |
| 106 | `NIntegrate[Exp[-x^2],{x,0,2}]` | `Sqrt[Pi]*Erf[2]/2` | pass `0.8820813907624221` | pass `0.8820813907624221` | pass `0.8820813907624221` |
| 107 | `NIntegrate[Exp[-(x-3)^2],{x,0,1000}]` | `Sqrt[Pi]*(Erf[997]+Erf[3])/2` | pass `1.7724342737122787` | wrong `4.522726993111338*^-10` | wrong `4.522726993111338*^-10` |
| 108 | `NIntegrate[Exp[-1000*(x-1/3)^2],{x,0,1}]` | `Sqrt[Pi/1000]*(Erf[Sqrt[1000]/3]+Erf[2*Sqrt[1000]/3])/2` | wrong `3.969649529241594*^-13` | pass `0.05604991216397912` | pass `0.05604991216397912` |
| 109 | `NIntegrate[1/Sqrt[x],{x,0,1}]` | `2` | pass `2.` | pass `2.0000000000000013` | pass `2.0000000000000013` |
| 110 | `NIntegrate[Log[x],{x,0,1}]` | `-1` | pass `-0.9999999999999999` | pass `-0.9999999999999969` | pass `-0.9999999999999969` |
| 111 | `NIntegrate[Abs[x-1/3],{x,0,1}]` | `5/18` | pass `0.27777777777777773` | pass `0.2777777777777778` | pass `0.2777777777777778` |
| 112 | `NIntegrate[1/(1+x^2),{x,0,Infinity}]` | `Pi/2` | pass `1.5707963265948965` | pass `1.5707963267948943` | pass `1.5707963267948943` |
| 113 | `NIntegrate[Sin[100*x],{x,0,1}]` | `(1-Cos[100])/100` | pass `0.0013768112771227754` | pass `0.0013768112771231477` | pass `0.0013768112771231477` |
| 114 | `NIntegrate[1/x^2,{x,-1,1}]` | `positive infinity` | wrong `7.781575520833349*^18` | warning `1.0829777134209054*^16` | warning `1.0829777134209054*^16` |

## General calculations and reported issues

| ID | Input | Reference | Cassette September | 0.5.0 | December main |
|---|---|---|---|---|---|
| 115 | `2+3*4` | `14` | pass `14` | pass `14` | pass `14` |
| 116 | `-2^2` | `-4` | pass `-4` | pass `-4` | pass `-4` |
| 117 | `2^3^2` | `512` | pass `512` | pass `512` | pass `512` |
| 118 | `1/3+1/6` | `1/2` | pass `1/2` | pass `1/2` | pass `1/2` |
| 119 | `100!-99!*100` | `0` | pass `0` | pass `0` | pass `0` |
| 120 | `Sqrt[-4]` | `2*I` | pass `2*I` | pass `2*I` | pass `2*I` |
| 121 | `Sin[Pi/6]` | `1/2` | pass `1/2` | pass `1/2` | pass `1/2` |
| 122 | `Cos[Pi/3]` | `1/2` | pass `1/2` | pass `1/2` | pass `1/2` |
| 123 | `Log[2,1024]` | `10` | pass `10` | pass `10` | pass `10` |
| 124 | `Binomial[20,10]` | `184756` | pass `184756` | pass `184756` | pass `184756` |
| 125 | `GCD[84,126]` | `42` | pass `42` | pass `42` | pass `42` |
| 126 | `Mod[-7,3]` | `2` | pass `2` | pass `2` | pass `2` |
| 127 | `Det[{{1,2},{3,4}}]` | `-2` | pass `-2` | pass `-2` | pass `-2` |
| 128 | `Tr[Inverse[{{1,2},{3,4}}]]` | `-5/2` | pass `-5/2` | pass `-5/2` | pass `-5/2` |
| 129 | `Total[Eigenvalues[{{2,1},{1,2}}]]` | `4` | pass `4` | pass `4` | pass `4` |
| 130 | `Mean[{1,2,3,4}]` | `5/2` | pass `5/2` | pass `5/2` | pass `5/2` |
| 131 | `Variance[{1,2,3,4}]` | `5/3` | pass `5/3` | pass `5/3` | pass `5/3` |
| 132 | `Sum[k^2,{k,1,100}]` | `338350` | pass `338350` | pass `338350` | pass `338350` |
| 133 | `Sum[1/k^2,{k,1,Infinity}]` | `Pi^2/6` | pass `Pi^2/6` | pass `Pi^2/6` | pass `Pi^2/6` |
| 134 | `Product[k,{k,1,6}]` | `720` | pass `720` | pass `720` | pass `720` |
| 135 | `Limit[Sin[x]/x,x->0]` | `1` | pass `1` | pass `1` | pass `1` |
| 136 | `Limit[(1+1/x)^x,x->Infinity]` | `E` | pass `E` | pass `E` | pass `E` |
| 137 | `Limit[t*E^(-s*t),t->Infinity,Assumptions->s>0]` | `0` | unsolved `Limit[t/E^(s*t), t -> Infinity, Assumptions -> s > 0]` | wrong `Infinity` | wrong `Infinity` |
| 138 | `D[x^3*Sin[x],x]` | `3*x^2*Sin[x]+x^3*Cos[x]` | pass `x^3*Cos[x] + 3*x^2*Sin[x]` | pass `x^3*Cos[x] + 3*x^2*Sin[x]` | pass `x^3*Cos[x] + 3*x^2*Sin[x]` |
| 139 | `D[Log[1+x^2],x]` | `2*x/(1+x^2)` | pass `(2*x)/(1 + x^2)` | pass `(2*x)/(1 + x^2)` | pass `(2*x)/(1 + x^2)` |
| 140 | `D[Exp[x^2],x]` | `2*x*Exp[x^2]` | pass `2*E^x^2*x` | pass `2*E^x^2*x` | pass `2*E^x^2*x` |
| 141 | `D[x^x,x]` | `x^x*(1+Log[x])` | pass `x^x*(1 + Log[x])` | pass `x^x*(1 + Log[x])` | pass `x^x*(1 + Log[x])` |
| 142 | `Factor[x^2-1]` | `x^2-1` | pass `(-1 + x)*(1 + x)` | pass `(-1 + x)*(1 + x)` | pass `(-1 + x)*(1 + x)` |
| 143 | `Expand[(x+2)^3]` | `x^3+6*x^2+12*x+8` | pass `8 + 12*x + 6*x^2 + x^3` | pass `8 + 12*x + 6*x^2 + x^3` | pass `8 + 12*x + 6*x^2 + x^3` |
| 144 | `Simplify[Sin[x]^2+Cos[x]^2]` | `1` | pass `1` | pass `1` | pass `1` |
| 145 | `x/.First[Solve[2*x+3==11,x]]` | `4` | pass `4` | pass `4` | pass `4` |
| 146 | `Sort[x/.Solve[x^2-5*x+6==0,x]]` | `{2,3}` | pass `{2, 3}` | pass `{2, 3}` | pass `{2, 3}` |
| 147 | `{x,y}/.First[Solve[{x+y==5,x-y==1},{x,y}]]` | `{3,2}` | pass `{3, 2}` | pass `{3, 2}` | pass `{3, 2}` |
| 148 | `NMinValue[Cos[x],x]` | `-1` | wrong `1.` | wrong `1.` | wrong `1.` |
| 149 | `First[Minimize[{x*y,x^2+y^2<=4},{x,y}]]` | `-2` | wrong `0` | wrong `0` | wrong `0` |
| 150 | `First[NMaximize[{2*x-y,x+y>=1,x>=0,y>=0},{x,y}]]` | `positive infinity` | wrong `1.7974673383024485*^308` | wrong `2.` | wrong `2.` |
| 151 | `NIntegrate[x^2*Boole[x^2+y^2<1],{x,-1,1},{y,-1,1}]` | `Pi/4` | timeout `TIMEOUT` | pass `0.7853981633974483` | pass `0.7853981633974483` |
| 152 | `Integrate[Sin[t]*E^(-I*t),{t,0,2}]` | `(1-Exp[-4*I])/4-I` | indeterminate `Indeterminate` | unsolved `Integrate[Sin[t]/E^(I*t), {t, 0, 2}]` | unsolved `Integrate[Sin[t]/E^(I*t), {t, 0, 2}]` |

## Additional definite integrals

| ID | Input | Reference | Cassette September | 0.5.0 | December main |
|---|---|---|---|---|---|
| 153 | `Integrate[1/(1+x^2),{x,-1,1}]` | `Pi/2` | pass `Pi/2` | pass `Pi/2` | pass `Pi/2` |
| 154 | `Integrate[1/(1-x^2),{x,-1/2,1/2}]` | `Log[3]` | pass `(I*Pi + Log[3/2])/2 + (-I*Pi + Log[2])/2 + Log[3/2]/2 + Log[2]/2` | pass `Log[3/2] + Log[2]` | pass `Log[3/2] + Log[2]` |
| 155 | `Integrate[1/(1-x^2),{x,-2,2}]` | `divergent` | wrong `(I*Pi + Log[3])/2 - I/2*Pi + Log[3]/2` | pass `Integrate[(1 - x^2)^(-1), {x, -2, 2}]` | pass `Integrate[(1 - x^2)^(-1), {x, -2, 2}]` |
| 156 | `Integrate[1/(1-x)^2,{x,-1,2}]` | `positive infinity` | wrong `-3/2` | pass `Integrate[(1 - x)^(-2), {x, -1, 2}]` | pass `Integrate[(1 - x)^(-2), {x, -1, 2}]` |
| 157 | `Integrate[Tan[x],{x,0,Pi}]` | `divergent` | wrong `-I*Pi` | pass `Integrate[Tan[x], {x, 0, Pi}]` | pass `Integrate[Tan[x], {x, 0, Pi}]` |
| 158 | `Integrate[1/Cos[x]^2,{x,0,Pi}]` | `positive infinity` | wrong `0` | pass `Integrate[Sec[x]^2, {x, 0, Pi}]` | pass `Integrate[Sec[x]^2, {x, 0, Pi}]` |
| 159 | `Integrate[1/(x^2-4),{x,1,3}]` | `divergent` | wrong `(-1/4*I)*Pi + Log[3]/4 - Log[5]/4` | pass `Integrate[(-4 + x^2)^(-1), {x, 1, 3}]` | pass `Integrate[(-4 + x^2)^(-1), {x, 1, 3}]` |
| 160 | `Integrate[1/(x^2-4),{x,3,4}]` | `Log[5/3]/4` | pass `Log[2]/4 + Log[5]/4 - Log[6]/4` | pass `(I*Pi + Log[2])/4 - I/4*Pi + Log[5]/4 - Log[6]/4` | pass `(I*Pi + Log[2])/4 - I/4*Pi + Log[5]/4 - Log[6]/4` |
| 161 | `Integrate[Sqrt[x^2],{x,-1,1}]` | `1` | unsolved `Integrate[Sqrt[x^2], {x, -1, 1}]` | pass `1` | pass `1` |
| 162 | `Integrate[Sqrt[(x-2)^2],{x,0,3}]` | `5/2` | unsolved `Integrate[Sqrt[(-2 + x)^2], {x, 0, 3}]` | unsolved `Integrate[Sqrt[(-2 + x)^2], {x, 0, 3}]` | unsolved `Integrate[Sqrt[(-2 + x)^2], {x, 0, 3}]` |
| 163 | `Integrate[Abs[Sin[x]],{x,0,2*Pi}]` | `4` | unsolved `Integrate[Abs[Sin[x]], {x, 0, 2*Pi}]` | unsolved `Integrate[Abs[Sin[x]], {x, 0, 2*Pi}]` | unsolved `Integrate[Abs[Sin[x]], {x, 0, 2*Pi}]` |
| 164 | `Integrate[Abs[Cos[x]],{x,0,2*Pi}]` | `4` | unsolved `Integrate[Abs[Cos[x]], {x, 0, 2*Pi}]` | unsolved `Integrate[Abs[Cos[x]], {x, 0, 2*Pi}]` | unsolved `Integrate[Abs[Cos[x]], {x, 0, 2*Pi}]` |
| 165 | `Integrate[Abs[x^2-1],{x,-2,2}]` | `4` | unsolved `Integrate[Abs[-1 + x^2], {x, -2, 2}]` | unsolved `Integrate[Abs[-1 + x^2], {x, -2, 2}]` | unsolved `Integrate[Abs[-1 + x^2], {x, -2, 2}]` |
| 166 | `Integrate[1/(2+Cos[x]),{x,0,2*Pi}]` | `2*Pi/Sqrt[3]` | unsolved `Integrate[(2 + Cos[x])^(-1), {x, 0, 2*Pi}]` | unsolved `Integrate[(2 + Cos[x])^(-1), {x, 0, 2*Pi}]` | unsolved `Integrate[(2 + Cos[x])^(-1), {x, 0, 2*Pi}]` |
| 167 | `Integrate[1/(2+Sin[x]),{x,0,2*Pi}]` | `2*Pi/Sqrt[3]` | unsolved `Integrate[(2 + Sin[x])^(-1), {x, 0, 2*Pi}]` | unsolved `Integrate[(2 + Sin[x])^(-1), {x, 0, 2*Pi}]` | unsolved `Integrate[(2 + Sin[x])^(-1), {x, 0, 2*Pi}]` |
| 168 | `Integrate[Sin[x]^2,{x,0,2*Pi}]` | `Pi` | pass `Pi` | pass `Pi` | pass `Pi` |
| 169 | `Integrate[Cos[x]^4,{x,0,2*Pi}]` | `3*Pi/4` | pass `(3*Pi)/4` | pass `(3*Pi)/4` | pass `(3*Pi)/4` |
| 170 | `Integrate[Sin[x]/x,{x,-1,1}]` | `2*SinIntegral[1]` | pass `2*SinIntegral[1]` | pass `2*SinIntegral[1]` | pass `2*SinIntegral[1]` |
| 171 | `Integrate[Log[Abs[x]],{x,-1,1}]` | `-2` | unsolved `Integrate[Log[Abs[x]], {x, -1, 1}]` | pass `-2` | pass `-2` |
| 172 | `Integrate[x*Log[x],{x,0,1}]` | `-1/4` | indeterminate `Indeterminate` | pass `-1/4` | pass `-1/4` |
| 173 | `Integrate[Log[x]^2,{x,0,1}]` | `2` | indeterminate `Indeterminate` | pass `2` | pass `2` |
| 174 | `Integrate[1/(x*Log[x]),{x,2,4}]` | `Log[2]` | pass `-Log[Log[2]] + Log[Log[4]]` | pass `-Log[Log[2]] + Log[Log[4]]` | pass `-Log[Log[2]] + Log[Log[4]]` |
| 175 | `Integrate[1/(1+Exp[x]),{x,-1,1}]` | `1` | unsolved `Integrate[(1 + E^x)^(-1), {x, -1, 1}]` | unsolved `Integrate[(1 + E^x)^(-1), {x, -1, 1}]` | unsolved `Integrate[(1 + E^x)^(-1), {x, -1, 1}]` |
| 176 | `Integrate[1/(1+x^4),{x,0,Infinity}]` | `Pi/(2*Sqrt[2])` | unsolved `Integrate[(1 + x^4)^(-1), {x, 0, Infinity}]` | pass `-1/4*RootSum[1 + #1^4 & , Log[0 - #1]/#1^3 & ]` | pass `-1/4*RootSum[1 + #1^4 & , Log[0 - #1]/#1^3 & ]` |
| 177 | `Integrate[x/(1+x^2),{x,-1,1}]` | `0` | pass `0` | pass `0` | pass `0` |
| 178 | `Integrate[Exp[-x^2],{x,0,Infinity}]` | `Sqrt[Pi]/2` | pass `Sqrt[Pi]/2` | pass `Sqrt[Pi]/2` | pass `Sqrt[Pi]/2` |
| 179 | `Integrate[1/Sqrt[4-x^2],{x,-2,2}]` | `Pi` | pass `Pi` | pass `Pi` | pass `Pi` |
| 180 | `Integrate[1/Sqrt[1-x],{x,0,1}]` | `2` | unsolved `Integrate[1/Sqrt[1 - x], {x, 0, 1}]` | pass `2` | pass `2` |
| 181 | `Integrate[1/Sqrt[Abs[x]],{x,-1,1}]` | `4` | unsolved `Integrate[1/Sqrt[Abs[x]], {x, -1, 1}]` | pass `4` | pass `4` |
| 182 | `Integrate[1/(x^2+2*x+2),{x,-2,0}]` | `Pi/2` | pass `Pi/2` | pass `Pi/2` | pass `Pi/2` |
| 183 | `Integrate[x^2/(1+x^2),{x,-1,1}]` | `2-Pi/2` | pass `2 - Pi/2` | pass `2 - Pi/2` | pass `2 - Pi/2` |
| 184 | `Integrate[x^3/(x^2+1),{x,0,1}]` | `(1-Log[2])/2` | pass `1/2 - Log[2]/2` | pass `1/2 - Log[2]/2` | pass `1/2 - Log[2]/2` |
| 185 | `Integrate[Sqrt[1-x^2],{x,1,-1}]` | `-Pi/2` | pass `-1/2*Pi` | pass `-1/2*Pi` | pass `-1/2*Pi` |
| 186 | `Integrate[1/x,{x,-2,-1}]` | `-Log[2]` | pass `-Log[2]` | pass `-Log[2]` | pass `-Log[2]` |
| 187 | `Integrate[Exp[-Abs[x]],{x,-Infinity,Infinity}]` | `2` | unsolved `Integrate[E^(-Abs[x]), {x, -Infinity, Infinity}]` | pass `2` | pass `2` |
| 188 | `Integrate[Sin[x],{x,0,Infinity}]` | `divergent` | unsolved `Integrate[Sin[x], {x, 0, Infinity}]` | pass `Integrate[Sin[x], {x, 0, Infinity}]` | pass `Integrate[Sin[x], {x, 0, Infinity}]` |

## Gaussian peak sweep

| ID | Input | Reference | Cassette September | 0.5.0 | December main |
|---|---|---|---|---|---|
| 189 | `NIntegrate[Exp[-(x-1)^2],{x,0,10}]` | `Sqrt[Pi]*(Erf[9]+Erf[1])/2` | pass `1.633051058265185` | pass `1.6330510582668347` | pass `1.6330510582668347` |
| 190 | `NIntegrate[Exp[-(x-1)^2],{x,0,100}]` | `Sqrt[Pi]*(Erf[99]+Erf[1])/2` | pass `1.633051058265185` | pass `1.6330510582651856` | pass `1.6330510582651856` |
| 191 | `NIntegrate[Exp[-(x-1)^2],{x,0,1000}]` | `Sqrt[Pi]*(Erf[999]+Erf[1])/2` | pass `1.6330510582651845` | wrong `2.0252360235519563*^-20` | wrong `2.0252360235519563*^-20` |
| 192 | `NIntegrate[Exp[-(x-3)^2],{x,0,10}]` | `Sqrt[Pi]*(Erf[7]+Erf[3])/2` | pass `1.7724342737122791` | pass `1.7724342737122791` | pass `1.7724342737122791` |
| 193 | `NIntegrate[Exp[-(x-3)^2],{x,0,100}]` | `Sqrt[Pi]*(Erf[97]+Erf[3])/2` | pass `1.7724342737122787` | pass `1.7724342737122794` | pass `1.7724342737122794` |
| 194 | `NIntegrate[Exp[-(x-7)^2],{x,0,10}]` | `Sqrt[Pi]*(Erf[3]+Erf[7])/2` | pass `1.7724342737122791` | pass `1.7724342737122791` | pass `1.7724342737122791` |
| 195 | `NIntegrate[Exp[-(x-7)^2],{x,0,100}]` | `Sqrt[Pi]*(Erf[93]+Erf[7])/2` | pass `1.7724538509055172` | pass `1.772453850905517` | pass `1.772453850905517` |
| 196 | `NIntegrate[Exp[-(x-7)^2],{x,0,1000}]` | `Sqrt[Pi]*(Erf[993]+Erf[7])/2` | wrong `1.84259383049519*^-14` | wrong `2.899457800207272*^-9` | wrong `2.899457800207272*^-9` |
| 197 | `NIntegrate[Exp[-(x-23)^2],{x,0,100}]` | `Sqrt[Pi]*(Erf[77]+Erf[23])/2` | wrong `6.432046910970388*^-19` | pass `1.7724538509078243` | pass `1.7724538509078243` |
| 198 | `NIntegrate[Exp[-(x-23)^2],{x,0,1000}]` | `Sqrt[Pi]*(Erf[977]+Erf[23])/2` | pass `1.7724538509055168` | wrong `1.1352084865038174*^-97` | wrong `1.1352084865038174*^-97` |
