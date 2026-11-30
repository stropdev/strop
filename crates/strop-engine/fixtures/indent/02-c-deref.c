void f(int *p, int *q) {
  *p = 1;
  *q = 2;
  *p += *q;
  *q -= 1;
  if (*p) {
    *q = 0;
  }
}
