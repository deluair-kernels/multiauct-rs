#include <stdint.h>
#include <stdio.h>
#include <time.h>

typedef struct {
  double p, q;
  int focal;
} Step;
typedef struct {
  double price, sold, revenue, own, pay;
} Outcome;

static Outcome clear(Step *s, int n, double supply) {
  Outcome o = {0};
  while (n) {
    double pivot = s[n / 2].p, equal = 0, focal = 0;
    Outcome a = {0};
    int hi = 0, lo = n;
    for (int i = 0; i < lo;) {
      Step b = s[i];
      if (b.p < pivot) {
        s[i] = s[--lo];
        s[lo] = b;
        continue;
      }
      if (b.p > pivot) {
        s[i] = s[hi];
        s[hi++] = b;
        a.sold += b.q;
        a.revenue += b.q * b.p;
        if (b.focal) {
          a.own += b.q;
          a.pay += b.q * b.p;
        }
      } else {
        equal += b.q;
        if (b.focal)
          focal += b.q;
      }
      ++i;
    }
    if (hi && o.sold + a.sold >= supply) {
      n = hi;
      continue;
    }
    o.sold += a.sold;
    o.revenue += a.revenue;
    o.pay += a.pay;
    o.own += a.own;
    int filled = o.sold + equal >= supply;
    double take = filled ? supply - o.sold : equal,
           own = focal * (take / equal);
    o.sold += take;
    o.revenue += take * pivot;
    o.own += own;
    o.pay += own * pivot;
    if (filled) {
      o.price = pivot;
      break;
    }
    s += lo;
    n -= lo;
  }
  return o;
}
static __attribute__((noinline)) Outcome sweep(void) {
  Step steps[32];
  Outcome sums = {0};
  for (unsigned k = 0; k < 65536; k++) {
    for (int i = 0; i < 4; i++)
      for (int j = 0; j < 8; j++)
        steps[i * 8 + j] = (Step){8 + ((k >> (4 * i)) & 15) - j, 1, i == 0};
    Outcome o = clear(steps, 32, 15);
    sums.price += o.price;
    sums.sold += o.sold;
    sums.revenue += o.revenue;
    sums.own += o.own * 12;
    sums.pay += o.pay * 12;
  }
  return sums;
}
static __attribute__((noinline)) Outcome book_sweep(void) {
  Outcome sums = {0};
  for (unsigned k = 0; k < 65536; k++) {
    double other[23] = {0}, own[23] = {0};
    for (int i = 0; i < 4; i++) {
      int start = 15 - ((k >> (4 * i)) & 15);
      double *col = i ? other : own;
      for (int j = start; j < start + 8; j++)
        col[j] += 1;
    }
    Outcome o = {0};
    for (int j = 0; j < 23; j++) {
      double p = 23 - j, q = own[j] + other[j];
      if (o.sold + q >= 15) {
        double take = 15 - o.sold, accepted = own[j] * (take / q);
        o.price = p;
        o.sold = 15;
        o.revenue += p * take;
        o.own += accepted;
        o.pay += p * accepted;
        break;
      }
      o.sold += q;
      o.revenue += p * q;
      o.own += own[j];
      o.pay += p * own[j];
    }
    sums.price += o.price;
    sums.sold += o.sold;
    sums.revenue += o.revenue;
    sums.own += o.own * 12;
    sums.pay += o.pay * 12;
  }
  return sums;
}
static int64_t now(void) {
  struct timespec ts;
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return ts.tv_sec * 1000000000LL + ts.tv_nsec;
}
static void measure(Outcome (*kernel)(void)) {
  for (int i = -1; i < 9; i++) {
    int64_t t = now();
    __asm__ volatile("" ::: "memory");
    Outcome o = kernel();
    __asm__ volatile("" : : "m"(o) : "memory");
    int64_t dt = now() - t;
    if (i >= 0)
      printf("%lld %.17g %.17g %.17g %.17g %.17g\n", (long long)dt, o.price,
             o.sold, o.revenue, o.own, o.pay);
  }
}

int main(void) {
  measure(sweep);
  measure(book_sweep);
}
