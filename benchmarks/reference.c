// Same 32-lane demand layout, integer widths and sorted scan as Replay::totals.
#include <inttypes.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

enum { LANES = 32, TILE = 8 };
typedef struct {
  uint32_t price, demand[LANES];
} Step;
typedef struct {
  size_t end;
  uint32_t supply;
} Book;
typedef struct {
  uint64_t sold, uniform, pay;
} Outcome;

static __attribute__((noinline)) Outcome replay(const Step *restrict steps,
                                                const Book *restrict books,
                                                size_t first, size_t n) {
  uint64_t sold[TILE] = {0}, uniform[TILE] = {0}, pay[TILE] = {0};
  size_t start = first ? books[first - 1].end : 0;
  for (size_t i = first; i < n; i++) {
    for (int offset = 0; offset < LANES; offset += TILE) {
      uint32_t left[TILE], price[TILE] = {0}, supply = books[i].supply;
      for (int k = 0; k < TILE; k++)
        left[k] = supply;
      for (size_t j = start; j < books[i].end; j++) {
        const Step *s = steps + j;
        for (int k = 0; k < TILE; k++) {
          uint32_t take =
              left[k] < s->demand[k + offset] ? left[k] : s->demand[k + offset];
          left[k] -= take;
          if (take)
            price[k] = s->price;
          pay[k] += (uint64_t)s->price * take;
        }
      }
      for (int k = 0; k < TILE; k++) {
        sold[k] += supply - left[k];
        uniform[k] += (uint64_t)supply * (left[k] ? 0 : price[k]);
      }
    }
    start = books[i].end;
  }
  Outcome o = {0};
  for (int k = 0; k < TILE; k++) {
    o.sold += sold[k];
    o.uniform += uniform[k];
    o.pay += pay[k];
  }
  return o;
}
static int64_t now(void) {
  struct timespec ts;
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return ts.tv_sec * 1000000000LL + ts.tv_nsec;
}
typedef struct {
  Step *steps;
  Book *books;
  size_t first, end;
  Outcome value;
} Job;
static void *run(void *arg) {
  Job *j = arg;
  j->value = replay(j->steps, j->books, j->first, j->end);
  return NULL;
}
int main(int argc, char **argv) {
  if (argc != 2)
    return 1;
  int workers = atoi(argv[1]);
  if (workers < 1 || workers > 64)
    return 1;
  FILE *f = fopen("target/books.txt", "r"),
       *m = fopen("target/counts.bin", "rb");
  size_t n, rows;
  if (!f || !m || fscanf(f, "%zu%zu", &n, &rows) != 2)
    return 1;
  Step *steps = calloc(rows, sizeof(Step));
  Book *books = calloc(n, sizeof(Book));
  if (!steps || !books)
    return 1;
  size_t j = 0;
  for (size_t i = 0; i < n; i++) {
    if (fscanf(f, "%zu%u", &books[i].end, &books[i].supply) != 2 ||
        books[i].end > rows || books[i].end <= j)
      return 1;
    for (; j < books[i].end; j++) {
      uint8_t counts[LANES];
      uint32_t q;
      if (fscanf(f, "%u%u", &steps[j].price, &q) != 2 ||
          fread(counts, 1, LANES, m) != LANES)
        return 1;
      for (int k = 0; k < LANES; k++)
        steps[j].demand[k] = counts[k] * q;
    }
  }
  fclose(f);
  fclose(m);
  for (int i = -1; i < 9; i++) {
    int64_t t = now();
    __asm__ volatile("" ::: "memory");
    pthread_t handles[64];
    Job jobs[64];
    for (int w = 0; w < workers; w++) {
      jobs[w] =
          (Job){steps, books, n * w / workers, n * (w + 1) / workers, {0}};
      if (w == workers - 1)
        run(&jobs[w]);
      else if (pthread_create(&handles[w], NULL, run, &jobs[w]))
        return 1;
    }
    Outcome o = jobs[workers - 1].value;
    for (int w = 0; w < workers - 1; w++) {
      if (pthread_join(handles[w], NULL))
        return 1;
      o.sold += jobs[w].value.sold;
      o.uniform += jobs[w].value.uniform;
      o.pay += jobs[w].value.pay;
    }
    __asm__ volatile("" : : "m"(o) : "memory");
    int64_t dt = now() - t;
    if (i >= 0)
      printf("%" PRId64 " %" PRIu64 " %" PRIu64 " %" PRIu64 "\n", dt, o.sold,
             o.uniform, o.pay);
  }
  free(books);
  free(steps);
}
