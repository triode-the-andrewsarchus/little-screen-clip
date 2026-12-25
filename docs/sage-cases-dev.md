# SageMath calculation results

[Comparison and methodology](sage-evaluation-dev.md) · [Original Woxi cases with references](woxi-cases-dev.md)

Times are median warm evaluation times in milliseconds for each input. They include text formatting and exclude transport. Numerical integration returns a value and an estimated error. Case 149 shows the returned point. Case 150 uses a continuous linear program with the default HiGHS solver.

## Antiderivatives

| ID | Sage input | Sage output | Sage status | Woxi status | Sage ms | Woxi ms |
|---|---|---|---|---|---:|---:|
| 1 | `integrate(1,x)` | `x` | pass | pass | 0.1183 | 0.0936 |
| 2 | `integrate(x,x)` | `1/2*x^2` | pass | pass | 0.1499 | 0.1431 |
| 3 | `integrate(x^2,x)` | `1/3*x^3` | pass | pass | 0.1858 | 0.1737 |
| 4 | `integrate(3*x^2-2*x+7,x)` | `x^3 - x^2 + 7*x` | pass | pass | 0.2674 | 0.3362 |
| 5 | `integrate(x^(-3),x)` | `-1/2/x^2` | pass | pass | 0.1817 | 0.2614 |
| 6 | `integrate(sqrt(x),x)` | `2/3*x^(3/2)` | pass | pass | 0.1890 | 0.2152 |
| 7 | `integrate(1/sqrt(x),x)` | `2*sqrt(x)` | pass | pass | 0.1936 | 0.2921 |
| 8 | `integrate(1/x,x)` | `log(x)` | pass | pass | 0.1525 | 0.1775 |
| 9 | `integrate(1/(2*x+3),x)` | `1/2*log(2*x + 3)` | pass | pass | 0.2439 | 0.4226 |
| 10 | `integrate(1/(1-2*x),x)` | `-1/2*log(2*x - 1)` | pass | pass | 0.2511 | 0.4265 |
| 11 | `integrate(1/(1-x^2),x)` | `1/2*log(x + 1) - 1/2*log(x - 1)` | pass | pass | 0.3701 | 0.5348 |
| 12 | `integrate(1/(x^2-1),x)` | `-1/2*log(x + 1) + 1/2*log(x - 1)` | pass | pass | 0.3513 | 0.5152 |
| 13 | `integrate(1/(1+x^2),x)` | `arctan(x)` | pass | pass | 0.2715 | 0.2923 |
| 14 | `integrate(1/(4+x^2),x)` | `1/2*arctan(1/2*x)` | pass | pass | 0.3407 | 0.8743 |
| 15 | `integrate(x/(1+x^2),x)` | `1/2*log(x^2 + 1)` | pass | pass | 0.2565 | 0.6611 |
| 16 | `integrate(1/(x*(x+1)),x)` | `-log(x + 1) + log(x)` | pass | pass | 0.3044 | 0.6793 |
| 17 | `integrate(1/(x*(1+x)*(3+2*x)),x)` | `2/3*log(2*x + 3) - log(x + 1) + 1/3*log(x)` | pass | pass | 0.5338 | 2.7034 |
| 18 | `integrate(1/(x^2*(1+x)*(3+2*x)),x)` | `-1/3/x - 4/9*log(2*x + 3) + log(x + 1) - 5/9*log(x)` | pass | pass | 0.6164 | 3.2733 |
| 19 | `integrate(1/((x-1)*(2*x-1)*x),x)` | `-2*log(2*x - 1) + log(x - 1) + log(x)` | pass | pass | 0.5129 | 2.4613 |
| 20 | `integrate(1/((1+2*x)*(1+x^2)),x)` | `1/5*arctan(x) - 1/5*log(x^2 + 1) + 2/5*log(2*x + 1)` | pass | pass | 0.7130 | 2.8939 |
| 21 | `integrate(1/((x+1)*(x+2)*(2*x+3)*(x^2+1)),x)` | `-3/130*arctan(x) - 11/260*log(x^2 + 1) - 8/13*log(2*x + 3) + 1/5*log(x + 2) + 1/2*log(x + 1)` | pass | pass | 1.3140 | 4.8601 |
| 22 | `integrate(1/(x^2+2*x+1),x)` | `-1/(x + 1)` | pass | pass | 0.2765 | 0.3538 |
| 23 | `integrate(1/(1+x^2)^2,x)` | `1/2*x/(x^2 + 1) + 1/2*arctan(x)` | pass | pass | 0.4317 | 4.1319 |
| 24 | `integrate(1/(x^2*sqrt(4+x^2)),x)` | `-1/4*sqrt(x^2 + 4)/x` | pass | pass | 0.4706 | 1.0414 |
| 25 | `integrate(x^2/sqrt(1+x^2),x)` | `1/2*sqrt(x^2 + 1)*x - 1/2*arcsinh(x)` | pass | pass | 0.4400 | 0.9805 |
| 26 | `integrate(1/sqrt(1-x^2),x)` | `arcsin(x)` | pass | pass | 0.3574 | 0.4278 |
| 27 | `integrate(sqrt(1-x^2),x)` | `1/2*sqrt(-x^2 + 1)*x + 1/2*arcsin(x)` | pass | pass | 0.4730 | 8.6420 |
| 28 | `integrate(x*sqrt(1+x^2),x)` | `1/3*(x^2 + 1)^(3/2)` | pass | pass | 0.2698 | 0.6166 |
| 29 | `integrate(1/sqrt(1+x^2),x)` | `arcsinh(x)` | pass | pass | 0.2729 | 0.3790 |
| 30 | `integrate(exp(x),x)` | `e^x` | pass | pass | 0.1506 | 0.1441 |
| 31 | `integrate(exp(2*x+1),x)` | `1/2*e^(2*x + 1)` | pass | pass | 0.2447 | 0.3353 |
| 32 | `integrate(x*exp(x),x)` | `(x - 1)*e^x` | pass | pass | 0.3560 | 0.3385 |
| 33 | `integrate(x^2*exp(x),x)` | `(x^2 - 2*x + 2)*e^x` | pass | pass | 0.4063 | 0.4958 |
| 34 | `integrate(x*exp(-x^2),x)` | `-1/2*e^(-x^2)` | pass | pass | 0.2552 | 0.5571 |
| 35 | `integrate(exp(-x^2),x)` | `1/2*sqrt(pi)*erf(x)` | pass | pass | 0.4148 | 0.4787 |
| 36 | `integrate(log(x),x)` | `x*log(x) - x` | pass | pass | 0.1953 | 0.2503 |
| 37 | `integrate(x*log(x),x)` | `1/2*x^2*log(x) - 1/4*x^2` | pass | pass | 0.2730 | 0.5278 |
| 38 | `integrate(log(x)/x,x)` | `1/2*log(x)^2` | pass | pass | 0.2097 | 0.4694 |
| 39 | `integrate(1/(x*log(x)),x)` | `log(log(x))` | pass | pass | 0.2127 | 0.7785 |
| 40 | `integrate(sin(x),x)` | `-cos(x)` | pass | pass | 0.1721 | 0.1752 |
| 41 | `integrate(cos(x),x)` | `sin(x)` | pass | pass | 0.1505 | 0.1406 |
| 42 | `integrate(tan(x),x)` | `log(sec(x))` | pass | pass | 0.1801 | 0.2071 |
| 43 | `integrate(sin(3*x+2),x)` | `-1/3*cos(3*x + 2)` | pass | pass | 0.2602 | 0.3345 |
| 44 | `integrate(cos(2*x-1),x)` | `1/2*sin(2*x - 1)` | pass | pass | 0.2608 | 0.3264 |
| 45 | `integrate(sin(x)^2,x)` | `1/2*x - 1/4*sin(2*x)` | pass | pass | 0.4495 | 0.3485 |
| 46 | `integrate(cos(x)^2,x)` | `1/2*x + 1/4*sin(2*x)` | pass | pass | 0.4400 | 0.3438 |
| 47 | `integrate(sin(x)*cos(x),x)` | `-1/2*cos(x)^2` | pass | pass | 0.2182 | 0.2826 |
| 48 | `integrate(1/cos(x)^2,x)` | `tan(x)` | pass | pass | 0.3122 | 0.1962 |
| 49 | `integrate(x*sin(x),x)` | `-x*cos(x) + sin(x)` | pass | pass | 1.0619 | 0.3747 |
| 50 | `integrate(x*cos(x),x)` | `x*sin(x) + cos(x)` | pass | pass | 1.0035 | 0.3630 |
| 51 | `integrate(exp(x)*sin(x),x)` | `-1/2*(cos(x) - sin(x))*e^x` | pass | pass | 0.3753 | 0.5555 |
| 52 | `integrate(sin(x)/x,x)` | `-1/2*I*Ei(I*x) + 1/2*I*Ei(-I*x)` | pass | pass | 4.2897 | 0.2921 |
| 53 | `integrate(sin(x^2),x)` | `-1/4*(-1)^(3/4)*sqrt(pi)*(I*sqrt(-I)*erf((-1)^(1/4)*x) - I*(-1)^(1/4)*erf(sqrt(-I)*x))/sqrt(-I)` | pass | pass | 7.2310 | 5.6995 |
| 54 | `integrate(arctan(x),x)` | `x*arctan(x) - 1/2*log(x^2 + 1)` | pass | pass | 0.2901 | 0.4616 |
| 55 | `integrate(sinh(x),x)` | `cosh(x)` | pass | pass | 0.1616 | 0.1560 |
| 56 | `integrate(cosh(x),x)` | `sinh(x)` | pass | pass | 0.1487 | 0.1477 |
| 57 | `integrate(abs(x),x)` | `1/2*x*abs(x)` | pass | unsolved | 0.1774 | 0.1730 |
| 58 | `integrate(abs(2*x-1),x)` | `1/4*(2*x - 1)*abs(2*x - 1)` | pass | unsolved | 0.4548 | 0.2781 |
| 59 | `integrate(1/(1+exp(x)),x)` | `x - log(e^x + 1)` | pass | pass | 0.4456 | 1.0170 |
| 60 | `integrate(2*x/(x^2+3*x+2),x)` | `4*log(x + 2) - 2*log(x + 1)` | pass | pass | 0.4168 | 0.8669 |
| 61 | `integrate(1/((x+4)*(2*x+(-3))),x)` | `1/11*log(2*x - 3) - 1/11*log(x + 4)` | pass | pass | 0.4638 | 1.0830 |
| 62 | `integrate(1/((x+4)*(2*x+(-1))),x)` | `1/9*log(2*x - 1) - 1/9*log(x + 4)` | pass | pass | 0.5047 | 1.0791 |
| 63 | `integrate(1/((x+4)*(2*x+(1))),x)` | `1/7*log(2*x + 1) - 1/7*log(x + 4)` | pass | pass | 0.4347 | 1.0692 |
| 64 | `integrate(1/((x+4)*(2*x+(2))),x)` | `-1/6*log(x + 4) + 1/6*log(x + 1)` | pass | pass | 0.4595 | 1.0312 |
| 65 | `integrate(1/((x+4)*(3*x+(-3))),x)` | `-1/15*log(x + 4) + 1/15*log(x - 1)` | pass | pass | 0.4348 | 1.0592 |
| 66 | `integrate(1/((x+4)*(3*x+(-1))),x)` | `1/13*log(3*x - 1) - 1/13*log(x + 4)` | pass | pass | 0.4824 | 1.0759 |
| 67 | `integrate(1/((x+4)*(3*x+(1))),x)` | `1/11*log(3*x + 1) - 1/11*log(x + 4)` | pass | pass | 0.4771 | 1.0675 |
| 68 | `integrate(1/((x+4)*(3*x+(2))),x)` | `1/10*log(3*x + 2) - 1/10*log(x + 4)` | pass | pass | 0.4837 | 1.0655 |
| 69 | `integrate(1/((x+4)*(5*x+(-3))),x)` | `1/23*log(5*x - 3) - 1/23*log(x + 4)` | pass | pass | 0.4569 | 1.0723 |
| 70 | `integrate(1/((x+4)*(5*x+(-1))),x)` | `1/21*log(5*x - 1) - 1/21*log(x + 4)` | pass | pass | 0.5200 | 1.0775 |
| 71 | `integrate(1/((x+4)*(5*x+(1))),x)` | `1/19*log(5*x + 1) - 1/19*log(x + 4)` | pass | pass | 0.4483 | 1.0668 |
| 72 | `integrate(1/((x+4)*(5*x+(2))),x)` | `1/18*log(5*x + 2) - 1/18*log(x + 4)` | pass | pass | 0.4895 | 1.0585 |
| 73 | `integrate(1/((x+4)*(7*x+(-3))),x)` | `1/31*log(7*x - 3) - 1/31*log(x + 4)` | pass | pass | 0.4605 | 1.0696 |
| 74 | `integrate(1/((x+4)*(7*x+(-1))),x)` | `1/29*log(7*x - 1) - 1/29*log(x + 4)` | pass | pass | 0.4465 | 1.0723 |
| 75 | `integrate(1/((x+4)*(7*x+(1))),x)` | `1/27*log(7*x + 1) - 1/27*log(x + 4)` | pass | pass | 0.5030 | 1.0636 |
| 76 | `integrate(1/((x+4)*(7*x+(2))),x)` | `1/26*log(7*x + 2) - 1/26*log(x + 4)` | pass | pass | 0.4623 | 1.0613 |

## Definite integrals

| ID | Sage input | Sage output | Sage status | Woxi status | Sage ms | Woxi ms |
|---|---|---|---|---|---:|---:|
| 77 | `integrate(x^2,x,0,1)` | `1/3` | pass | pass | 0.7823 | 0.2096 |
| 78 | `integrate(x^3,x,-1,2)` | `15/4` | pass | pass | 0.8107 | 0.1995 |
| 79 | `integrate(sin(x),x,0,pi)` | `2` | pass | pass | 1.4962 | 0.1977 |
| 80 | `integrate(cos(x),x,0,pi/2)` | `1` | pass | pass | 1.9648 | 0.2212 |
| 81 | `integrate(sin(x)^2,x,0,pi)` | `1/2*pi` | pass | pass | 1.5521 | 0.4236 |
| 82 | `integrate(abs(x),x,-2,1)` | `5/2` | pass | pass | 0.8675 | 0.2794 |
| 83 | `integrate(abs(2*x-1),x,0,2)` | `5/2` | pass | pass | 1.2306 | 0.4863 |
| 84 | `integrate(sqrt(1-x^2),x,-1,1)` | `1/2*pi` | pass | pass | 15.9691 | 0.4004 |
| 85 | `integrate(1/(1+x^2),x,0,1)` | `1/4*pi` | pass | pass | 2.3352 | 0.3537 |
| 86 | `integrate(1/(1-x^2),x,0,1/2)` | `1/2*log(2) + 1/2*log(3/2)` | pass | pass | 3.6084 | 0.8386 |
| 87 | `integrate(1/(x^2*sqrt(4+x^2)),x,1,2)` | `1/4*sqrt(5) - 1/4*sqrt(2)` | pass | pass | 4.9392 | 1.2882 |
| 88 | `integrate(1/x,x,1,e)` | `1` | pass | pass | 2.2910 | 0.2162 |
| 89 | `integrate(log(x),x,0,1)` | `-1` | pass | pass | 0.7469 | 77.2557 |
| 90 | `integrate(1/sqrt(x),x,0,1)` | `2` | pass | pass | 0.7530 | 0.4159 |
| 91 | `integrate(1/sqrt(1-x^2),x,-1,1)` | `pi` | pass | pass | 11.0548 | 0.5390 |
| 92 | `integrate(exp(-x),x,0,oo)` | `1` | pass | pass | 0.8504 | 0.3698 |
| 93 | `integrate(exp(-x^2),x,-oo,oo)` | `sqrt(pi)` | pass | pass | 1.8112 | 0.1908 |
| 94 | `integrate(1/(1+x^2),x,-oo,oo)` | `pi` | pass | pass | 1.5436 | 0.4682 |
| 95 | `integrate(sin(x)/x,x,0,oo)` | `1/2*pi` | pass | pass | 1.0920 | 0.3881 |
| 96 | `integrate(x*exp(-x),x,0,oo)` | `1` | pass | pass | 0.7090 | 0.6045 |
| 97 | `integrate(floor(x),x,0,3)` | `3` | pass | unsolved | 3.0595 | 0.1743 |
| 98 | `integrate(sgn(x),x,-2,3)` | `1` | pass | pass | 0.8413 | 0.1295 |
| 99 | `integrate(1/x,x,-1,1)` | `ValueError: Integral is divergent.` | pass | pass | 0.8207 | 0.5218 |
| 100 | `integrate(1/x^2,x,-1,1)` | `ValueError: Integral is divergent.` | pass | pass | 4.2620 | 0.4961 |
| 101 | `integrate(1/(x-1)^2,x,0,2)` | `ValueError: Integral is divergent.` | pass | pass | 4.2239 | 0.7054 |
| 102 | `integrate(1/(x-1),x,0,3)` | `ValueError: Integral is divergent.` | pass | pass | 4.4011 | 0.6401 |
| 103 | `integrate(1/x,x,0,1)` | `ValueError: Integral is divergent.` | pass | pass | 1.6760 | 0.2658 |
| 104 | `integrate(1/sqrt(x),x,1,oo)` | `ValueError: Integral is divergent.` | pass | pass | 2.4848 | 0.4298 |

## Numerical integrals

| ID | Sage input | Sage output | Sage status | Woxi status | Sage ms | Woxi ms |
|---|---|---|---|---|---:|---:|
| 105 | `numerical_integral(sin(x),0,pi)` | `(2.0, 2.220446049250313e-14)` | pass | pass | 0.4089 | 0.1473 |
| 106 | `numerical_integral(exp(-x^2),0,2)` | `(0.8820813907624216, 9.793070696178203e-15)` | pass | pass | 0.3621 | 0.2529 |
| 107 | `numerical_integral(exp(-(x-3)^2),0,1000)` | `(1.7724342737122785, 1.716253131972545e-08)` | pass | wrong | 0.3943 | 0.3020 |
| 108 | `numerical_integral(exp(-1000*(x-1/3)^2),0,1)` | `(0.056049912163979296, 5.413133146586757e-08)` | pass | pass | 0.3996 | 0.4030 |
| 109 | `numerical_integral(1/sqrt(x),0,1)` | `(1.9999999786621023, 1.8749275916172408e-06)` | precision | pass | 0.5141 | 0.6581 |
| 110 | `numerical_integral(log(x),0,1)` | `(-0.9999999984543851, 6.984563559375664e-07)` | pass | pass | 0.2496 | 0.3854 |
| 111 | `numerical_integral(abs(x-1/3),0,1)` | `(0.2777777884071923, 7.136865077281374e-07)` | precision | pass | 0.2080 | 0.2120 |
| 112 | `numerical_integral(1/(1+x^2),0,oo)` | `(1.5707963267948968, 2.5777911982728316e-10)` | pass | pass | 0.7912 | 0.4194 |
| 113 | `numerical_integral(sin(100*x),0,1)` | `(0.00137681127712307, 7.105427357601002e-15)` | pass | pass | 0.1902 | 0.3204 |
| 114 | `numerical_integral(1/x^2,-1,1)` | `(23213.919887763892, nan)` | invalid estimate | warning | 0.2873 | 4.4267 |

## Other calculations

| ID | Sage input | Sage output | Sage status | Woxi status | Sage ms | Woxi ms |
|---|---|---|---|---|---:|---:|
| 115 | `2+3*4` | `14` | pass | pass | 0.0496 | 0.0739 |
| 116 | `-2^2` | `-4` | pass | pass | 0.0390 | 0.0569 |
| 117 | `2^3^2` | `512` | pass | pass | 0.0404 | 0.0639 |
| 118 | `1/3+1/6` | `1/2` | pass | pass | 0.0441 | 0.0818 |
| 119 | `factorial(100)-factorial(99)*100` | `0` | pass | pass | 0.0604 | 0.0930 |
| 120 | `sqrt(-4)` | `2*I` | pass | pass | 0.1189 | 0.0731 |
| 121 | `sin(pi/6)` | `1/2` | pass | pass | 0.0712 | 0.0986 |
| 122 | `cos(pi/3)` | `1/2` | pass | pass | 0.0646 | 0.0945 |
| 123 | `log(1024,2)` | `10` | pass | pass | 0.0663 | 0.0663 |
| 124 | `binomial(20,10)` | `184756` | pass | pass | 0.0569 | 0.0648 |
| 125 | `gcd(84,126)` | `42` | pass | pass | 0.0451 | 0.0629 |
| 126 | `(-7)%3` | `2` | pass | pass | 0.0388 | 0.0610 |
| 127 | `matrix([[1,2],[3,4]]).det()` | `-2` | pass | pass | 0.1313 | 0.0758 |
| 128 | `matrix([[1,2],[3,4]]).inverse().trace()` | `-5/2` | pass | pass | 0.1333 | 0.0804 |
| 129 | `sum(matrix([[2,1],[1,2]]).eigenvalues())` | `4` | pass | pass | 0.6496 | 0.0696 |
| 130 | `mean([1,2,3,4])` | `5/2` | pass | pass | 0.0811 | 0.0475 |
| 131 | `variance([1,2,3,4])` | `5/3` | pass | pass | 0.0748 | 0.0492 |
| 132 | `sum(k^2,k,1,100)` | `338350` | pass | pass | 0.4923 | 0.2819 |
| 133 | `sum(1/k^2,k,1,oo)` | `1/6*pi^2` | pass | pass | 3.6030 | 0.2654 |
| 134 | `prod(k for k in range(1,7))` | `720` | pass | pass | 0.0897 | 0.0862 |
| 135 | `limit(sin(x)/x,x=0)` | `1` | pass | pass | 1.0458 | 0.1652 |
| 136 | `limit((1+1/x)^x,x=oo)` | `e` | pass | pass | 1.5657 | 0.2607 |
| 137 | `assume(s>0) followed by limit(t*e^(-s*t),t=oo)` | `0` | pass | wrong | 1.4477 | 0.6000 |
| 138 | `diff(x^3*sin(x),x)` | `x^3*cos(x) + 3*x^2*sin(x)` | pass | pass | 0.4501 | 0.2433 |
| 139 | `diff(log(1+x^2),x)` | `2*x/(x^2 + 1)` | pass | pass | 0.0982 | 0.4327 |
| 140 | `diff(exp(x^2),x)` | `2*x*e^(x^2)` | pass | pass | 0.0753 | 0.1638 |
| 141 | `diff(x^x,x)` | `x^x*(log(x) + 1)` | pass | pass | 0.0527 | 0.1665 |
| 142 | `factor(x^2-1)` | `(x + 1)*(x - 1)` | pass | pass | 0.1331 | 0.1531 |
| 143 | `expand((x+2)^3)` | `x^3 + 6*x^2 + 12*x + 8` | pass | pass | 0.0813 | 0.2047 |
| 144 | `(sin(x)^2+cos(x)^2).simplify_full()` | `1` | pass | pass | 3.6222 | 0.2296 |
| 145 | `solve(2*x+3==11,x)[0].rhs()` | `4` | pass | pass | 0.8368 | 0.3067 |
| 146 | `sorted([r.rhs() for r in solve(x^2-5*x+6==0,x)])` | `[2, 3]` | pass | pass | 0.9571 | 0.4006 |
| 147 | `[sol[v] for sol in solve([x+y==5,x-y==1],x,y,solution_dict=True) for v in (x,y)]` | `[3, 2]` | pass | pass | 1.5058 | 0.4013 |
| 148 | `find_local_minimum(cos(x),0,2*pi)[0]` | `-1.0` | pass | wrong | 0.2633 | 0.1028 |
| 149 | `minimize_constrained(lambda p: p[0]*p[1], [lambda p: 4-p[0]^2-p[1]^2], [0.5,-0.25])` | `(1.413997249734337, -1.4144491920278182)` | optimizer miss | wrong | 37.7683 | 0.6645 |
| 150 | `Maximize 2*x-y with x+y>=1 and x,y>=0 via MixedIntegerLinearProgram (continuous variables)` | `MIPSolverException: HiGHS: Problem is unbounded` | pass | wrong | 0.5420 | 8.4859 |
| 151 | `numerical_integral(lambda a: numerical_integral(lambda b: a*a if a*a+b*b<1 else 0, -1,1)[0],-1,1)` | `(0.7853981784793136, 8.963888464950785e-07)` | precision | pass | 1397.0714 | 104.2474 |
| 152 | `integrate(sin(t)*e^(-I*t),t,0,2)` | `-1/4*(4*I*e^(4*I) + 1)*e^(-4*I) + 1/4` | pass | unsolved | 3.5517 | 0.7217 |

## Additional definite integrals

| ID | Sage input | Sage output | Sage status | Woxi status | Sage ms | Woxi ms |
|---|---|---|---|---|---:|---:|
| 153 | `integrate(1/(1+x^2),x,-1,1)` | `1/2*pi` | pass | pass | 2.7664 | 0.4315 |
| 154 | `integrate(1/(1-x^2),x,-1/2,1/2)` | `log(2) + log(3/2)` | pass | pass | 4.1420 | 1.0268 |
| 155 | `integrate(1/(1-x^2),x,-2,2)` | `ValueError: Integral is divergent.` | pass | pass | 10.9018 | 1.4177 |
| 156 | `integrate(1/(1-x)^2,x,-1,2)` | `ValueError: Integral is divergent.` | pass | pass | 4.4919 | 0.7876 |
| 157 | `integrate(tan(x),x,0,pi)` | `ValueError: Integral is divergent.` | pass | pass | 6.5284 | 0.5753 |
| 158 | `integrate(1/cos(x)^2,x,0,pi)` | `ValueError: Integral is divergent.` | pass | pass | 3.9138 | 0.4170 |
| 159 | `integrate(1/(x^2-4),x,1,3)` | `ValueError: Integral is divergent.` | pass | pass | 7.7119 | 1.1364 |
| 160 | `integrate(1/(x^2-4),x,3,4)` | `-1/4*log(6) + 1/4*log(5) + 1/4*log(2)` | pass | pass | 3.5764 | 1.2851 |
| 161 | `integrate(sqrt(x^2),x,-1,1)` | `1` | pass | pass | 1.7378 | 2.1164 |
| 162 | `integrate(sqrt((x-2)^2),x,0,3)` | `5/2` | pass | unsolved | 1.9694 | 0.3156 |
| 163 | `integrate(abs(sin(x)),x,0,2*pi)` | `4` | pass | unsolved | 63.4126 | 0.2126 |
| 164 | `integrate(abs(cos(x)),x,0,2*pi)` | `4` | pass | unsolved | 198.8245 | 0.2098 |
| 165 | `integrate(abs(x^2-1),x,-2,2)` | `4` | pass | unsolved | 33.6692 | 0.2280 |
| 166 | `integrate(1/(2+cos(x)),x,0,2*pi)` | `2/3*sqrt(3)*pi` | pass | unsolved | 3.0862 | 0.2946 |
| 167 | `integrate(1/(2+sin(x)),x,0,2*pi)` | `2/3*sqrt(3)*pi` | pass | unsolved | 2.9544 | 0.2872 |
| 168 | `integrate(sin(x)^2,x,0,2*pi)` | `pi` | pass | pass | 1.9057 | 0.4565 |
| 169 | `integrate(cos(x)^4,x,0,2*pi)` | `3/4*pi` | pass | pass | 1.9469 | 0.6244 |
| 170 | `integrate(sin(x)/x,x,-1,1)` | `pi - I*Ei(I) + I*Ei(-I)` | wrong | pass | 16.0216 | 0.4732 |
| 171 | `integrate(log(abs(x)),x,-1,1)` | `-2` | pass | pass | 4.3734 | 153.1588 |
| 172 | `integrate(x*log(x),x,0,1)` | `-1/4` | pass | pass | 0.8338 | 2.0835 |
| 173 | `integrate(log(x)^2,x,0,1)` | `2` | pass | pass | 0.8025 | 119.3074 |
| 174 | `integrate(1/(x*log(x)),x,2,4)` | `log(2*log(2)) - log(log(2))` | pass | pass | 2.5518 | 0.9922 |
| 175 | `integrate(1/(1+exp(x)),x,-1,1)` | `log((e + 1)*e^(-1)) - log(e + 1) + 2` | pass | unsolved | 6.5407 | 0.2819 |
| 176 | `integrate(1/(1+x^4),x,0,oo)` | `1/4*sqrt(2)*pi` | pass | pass | 2.1789 | 3.2844 |
| 177 | `integrate(x/(1+x^2),x,-1,1)` | `0` | pass | pass | 0.9250 | 0.8059 |
| 178 | `integrate(exp(-x^2),x,0,oo)` | `1/2*sqrt(pi)` | pass | pass | 0.8695 | 0.2104 |
| 179 | `integrate(1/sqrt(4-x^2),x,-2,2)` | `pi` | pass | pass | 6.6180 | 0.8702 |
| 180 | `integrate(1/sqrt(1-x),x,0,1)` | `2` | pass | pass | 0.8133 | 0.5869 |
| 181 | `integrate(1/sqrt(abs(x)),x,-1,1)` | `4` | pass | pass | 8.5695 | 1.1507 |
| 182 | `integrate(1/(x^2+2*x+2),x,-2,0)` | `1/2*pi` | pass | pass | 2.5654 | 0.9274 |
| 183 | `integrate(x^2/(1+x^2),x,-1,1)` | `-1/2*pi + 2` | pass | pass | 3.4466 | 0.8266 |
| 184 | `integrate(x^3/(x^2+1),x,0,1)` | `-1/2*log(2) + 1/2` | pass | pass | 2.8940 | 0.9421 |
| 185 | `integrate(sqrt(1-x^2),x,1,-1)` | `-1/2*pi` | pass | pass | 22.0010 | 0.4129 |
| 186 | `integrate(1/x,x,-2,-1)` | `-log(2)` | pass | pass | 2.0619 | 0.4131 |
| 187 | `integrate(exp(-abs(x)),x,-oo,oo)` | `2` | pass | pass | 1.8278 | 0.5225 |
| 188 | `integrate(sin(x),x,0,oo)` | `ind` | indeterminate | pass | 2.8045 | 0.2738 |

## Gaussian peak sweep

| ID | Sage input | Sage output | Sage status | Woxi status | Sage ms | Woxi ms |
|---|---|---|---|---|---:|---:|
| 189 | `numerical_integral(exp(-(x-1)^2),0,10)` | `(1.6330510582651847, 1.813050885274486e-14)` | pass | pass | 0.5178 | 0.3038 |
| 190 | `numerical_integral(exp(-(x-1)^2),0,100)` | `(1.633051058265185, 3.1387189176890207e-07)` | pass | pass | 0.3760 | 0.3278 |
| 191 | `numerical_integral(exp(-(x-1)^2),0,1000)` | `(1.6330510582651847, 9.718613426230958e-12)` | pass | wrong | 0.3855 | 0.2903 |
| 192 | `numerical_integral(exp(-(x-3)^2),0,10)` | `(1.7724342737122796, 1.9677973403101397e-14)` | pass | pass | 0.3331 | 0.2835 |
| 193 | `numerical_integral(exp(-(x-3)^2),0,100)` | `(1.7724342737122791, 3.1033395254606577e-13)` | pass | pass | 0.3509 | 0.3428 |
| 194 | `numerical_integral(exp(-(x-7)^2),0,10)` | `(1.7724342737122798, 1.9677973403101397e-14)` | pass | pass | 0.3201 | 0.2849 |
| 195 | `numerical_integral(exp(-(x-7)^2),0,100)` | `(1.7724538509055159, 2.2414706896123349e-10)` | pass | pass | 0.3485 | 0.3409 |
| 196 | `numerical_integral(exp(-(x-7)^2),0,1000)` | `(1.772453850905516, 1.9867235281364288e-14)` | pass | wrong | 0.3759 | 0.2917 |
| 197 | `numerical_integral(exp(-(x-23)^2),0,100)` | `(1.7724538509055012, 4.2340437911292383e-07)` | pass | pass | 0.3364 | 0.3478 |
| 198 | `numerical_integral(exp(-(x-23)^2),0,1000)` | `(1.772453850905516, 1.9527834685113647e-14)` | pass | wrong | 0.3796 | 0.2968 |
