# Security

## Reporting a vulnerability

Report it privately through GitHub: open the repository's **Security** tab and choose
**Report a vulnerability**. Only the maintainers see the report.

Do not put details of a vulnerability in a public issue, pull request or discussion.

## What quant_cbam does with files and the network

| Area | What it does | What it never does |
| --- | --- | --- |
| Network | Calculations use caller data, including holidays for sale dates and payment timing | Fetch, send telemetry or contact any host |
| Files | Python loads `libeuets_c` from the package folder, or from `QUANT_CBAM_LIBRARY` when set | Read or write any other file |
| The native boundary | Reads caller buffers only during a call. Callers must keep them immutable and supply the stated lengths. | Retain a caller's input pointer after returning |
| Prepared books | Own daily totals and supplied market data in memory. Keyed books also retain record versions and dated actions for replay. Python and C++ release the native handle after its last user. Native callers release it exactly once after all readers finish. | Persist a book to disk or send it to another process |

## Trust boundary: `QUANT_CBAM_LIBRARY`

The Python package runs native code, `libeuets_c`, in the caller's process. It loads it
once, when `quant_cbam` is imported, from `QUANT_CBAM_LIBRARY` if that is set, and otherwise
from the package folder. Whoever controls that variable, or can write to that folder,
chooses the code that runs with your privileges.

- **Loading runs code.** The operating system runs a library's initialisers when
  `ctypes` loads it, before the package checks anything. The checks that follow, that
  every function is present and that the ABI version fits, catch a wrong or stale build.
  They do not authenticate it: a hostile library can pass both.
- **A relative path is taken from the current directory** at import, not
  from the package. Set an absolute path.
- **Set it only in a trusted environment**, for example a development checkout or a test
  run, to a library you built from this repository. Do not set it from user input, a
  config file others can edit, or a shared or writable directory. In production, leave it
  unset and install the package, so the library comes from the package folder.
- The package never sets, reads or downloads anything else to find the library, and
  C++ programs link it at build time and never read the variable.
