# quantcbam documentation

The source of the quantcbam documentation site, built with [Mintlify](https://mintlify.com).
Run the commands below from the directory holding `docs.json`. Check library facts against the
docstrings in `python/quant_cbam/__init__.py`, the examples and `engine/reference/`.

## Preview

You need Node 22.20.0 or later.

```sh
npx mint@4.3.202 dev --no-open   # http://localhost:3000
```

## Checks

Run these before every commit. Build the native library first (Rust 1.82+, Python 3.9+).

```sh
../scripts/build-python.sh
python3 scripts/check-docs.py            # runs the examples and checks labels and headings
python3 -m unittest                      # tests of the checker
npx mint@4.3.202 broken-links            # every internal link
```

For a standalone docs checkout, give the library checkout as `check-docs.py --lib PATH` (the
default is the parent of `docs/`). In a read-only checkout, set `QUANT_CBAM_LIBRARY` to the
absolute path of a matching native build instead of building. `--no-cpp` skips the C++
examples; `CXX` picks the compiler (default `c++`).

## What `check-docs.py` checks

On every page: sidebar labels (`sidebarTitle`, else `title`) of 28 characters or fewer, and no
removed API names (common words such as `Market` count only in code). Also:

- Each Python example runs in a fresh, isolated process; its output must match exactly.
- Each C++ example with `main()` or an output block is built with `-std=c++17 -Wall -Wextra -Werror` against
  `cpp/include` and the release `libeuets_c.a`, and run. Its output must match too, unless only
  a Python output is given. A missing compiler, header or archive is reported as a skip.
- No Python `>>>` prompts.
- Every name in `quant_cbam.__all__` is the title or a heading of a Reference page.
- Examples that import NumPy or call a `*_array` function need NumPy in the Python that runs
  `check-docs.py` (`python -m pip install numpy`). Without it they are listed as
  `skipped: numpy missing` and counted in the summary line; they are never skipped silently.

## Writing examples

Cookbook recipes share `cookbook/scenario.py` and `cookbook/scenario.hpp`. Keep the
copies in `cookbook/index.mdx` identical so readers can save the file beside their program.
Link to the scenario in each recipe's **You need** section. Import just the names you use
with `from scenario import imports, declared` or include `#include "scenario.hpp"` and use
`scenario::imports` and `scenario::declared`. The checker adds this docs checkout's
`cookbook/` to the Python or C++ search path only for examples that request the scenario,
even if `--lib` points to a separate checkout.

In Reference and Cookbook, put each example in a `CodeGroup` with tabs titled `Python` and
`C++`, and one shared `text Output` block right after it:

````md
<CodeGroup>
```python Python wrap
from quant_cbam import last_week_of_quarter

print(last_week_of_quarter("2027-03-25"))
```

```cpp C++ wrap
#include "quant_cbam.hpp"

#include <iostream>

namespace qc = quant_cbam;

int main() {
    bool last = qc::last_week_of_quarter(qc::Date{2027, 3, 25});
    std::cout << (last ? "True" : "False") << "\n";
}
```
</CodeGroup>

```text Output wrap
True
```
````

- Include every import and setup line, and print results with `print()`.
- If the languages print different things, use `text Python output` and `text C++ output`.
- On Python-only pages, use `python wrap` followed by `text Output`.
- Only whitespace may separate an example from its output. Match the capitalization above.
- For an uncaught `QuantCbamError`, the output is its final line, such as
  `quant_cbam.MissingAuction: No auction is given for 2027-W11 ...`. A final `...` after a
  nonempty prefix lets the rest of the message vary. Any other exception fails the check.
- A Python block with no output must still compile. A text block right after Python needs an
  output label, so separate unrelated ones with prose.
- For a signature, use a valid Python stub (`def required_holding(obligation, as_of) -> int: ...`)
  and a C++ declaration inside `namespace quant_cbam { ... }`, with no output. Use
  `text Signature wrap` for class constructors.

## Badges

Reference and Cookbook pages start, under the front matter, with a badge for each language
they cover: gray for Python, blue for C++. Snapshots and batches has only the Python badge, and
the two C++ pages only the C++ one. `style.css` colours them to match the logo.

```mdx
<Badge color="gray" size="inline">Python</Badge> <Badge color="blue" size="inline">C++</Badge>
```

## The blog (off the site)

The blog is not published. Its posts, `scripts/build-blog.py` and its tests were removed in
one commit; the commit before it is tagged `archive/blog`. To bring the blog back, restore
those files from the tag (`git checkout archive/blog -- docs/blog docs/scripts/build-blog.py
docs/scripts/test_build_blog.py`), the Blog tab in `docs.json`, the blog block in `style.css`,
the blog rules in `check-docs.py` and its tests, and this section of the README.
