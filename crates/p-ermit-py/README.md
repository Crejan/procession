# p-ermit-py

The Python package `p_ermit`: the checks of `p-ermit` and the adapter's side of
place's adapter contract, as a binding of the Rust code (PyO3, the stable ABI of
Python 3.12), not a port of it. What it offers: [`SPEC.md`](SPEC.md). Why it is
a binding: [`python-binding-of-p-ermit`](../../doc/adr/python-binding-of-p-ermit.md).

An adapter written with it:

```python
import sys, traceback
from p_ermit import adapter

def main():
    call = adapter.read_call(sys.argv, sys.stdin)
    if call.verb == "act":
        adapter.check_params(DESCRIPTION, call.action, call.params)
        ...
    adapter.refuse("not built")

try:
    main()
except Exception:
    traceback.print_exc()
    sys.exit(3)
```

[`tests/dummy_adapter.py`](tests/dummy_adapter.py) is a whole one.

A release has the wheel as an asset of its own
([`ci/package/README.md`](../../ci/package/README.md)); how a site takes it:
[`doc/mvp-install.md`](../../doc/mvp-install.md), section 4.

License: MIT OR Apache-2.0.
