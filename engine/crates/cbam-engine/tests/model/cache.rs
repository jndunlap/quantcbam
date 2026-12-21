//! Cache the raw DOT, never the Rust graph or the verdict. Every hit goes
//! through the same parser and comparison as a fresh run.
use super::repo;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn labels_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/model/labels.py")
}

// SHA-256 from the Python standard library keeps the test dependency-free on
// both macOS and Linux. Encode the ordered arguments and named file digests
// unambiguously. Only per-invocation output paths are placeholders.
/// warpspec, as scripts/fetch-tools.sh installs it.
fn warpspec() -> PathBuf {
    std::env::var_os("WARPSPEC")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo().join("tools/warpspec/node_modules/.bin/warpspec"))
}

fn cache_path(jar: &Path, config: &str, args: &[&str]) -> PathBuf {
    let output = Command::new("python3")
        .current_dir(repo().join("engine/tla"))
        .args([
            "-c",
            r#"
import hashlib, json, pathlib, sys
def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()
jar, config = map(pathlib.Path, sys.argv[1:3])
files = [(p.name, sha(p)) for p in sorted(pathlib.Path('.').glob('*.tla'))]
data = [sha(jar), sys.argv[4:], sha(config), files, sha(pathlib.Path(sys.argv[3]))]
print(hashlib.sha256(json.dumps(data, separators=(',', ':')).encode()).hexdigest())
"#,
        ])
        .arg(jar)
        .arg(config)
        .arg(labels_script())
        .args(args)
        .output()
        .expect("run python3 to hash the model inputs");
    assert!(
        output.status.success(),
        "hashing {config}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let key = std::str::from_utf8(&output.stdout).unwrap().trim();
    assert!(key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit()));
    repo()
        .join("engine/target/graph-cache")
        .join(format!("{key}.dot"))
}

/// Use an exclusive directory on the cache filesystem. Separate cargo
/// processes may compare the same model concurrently, including on a miss.
struct Work(PathBuf);

impl Work {
    fn new(config: &str) -> Self {
        let root = repo().join("engine/target/tlc");
        fs::create_dir_all(&root).unwrap();
        // A generated configuration is passed by its full path; name the directory after the file.
        let name = Path::new(config).file_name().unwrap().to_string_lossy();
        for n in 0.. {
            let dir = root.join(format!("{name}-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create {}: {e}", dir.display()),
            }
        }
        unreachable!()
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn with_dump<T>(module: &str, config: &str, read: impl FnOnce(&Path) -> T) -> T {
    let jar = std::env::var_os("TLA2TOOLS_JAR")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo().join("tools/tla2tools.jar"));
    let jar = jar
        .canonicalize()
        .unwrap_or_else(|e| panic!("{}: {e}. Run scripts/fetch-tools.sh.", jar.display()));
    // warpspec writes the same DOT as TLC (`-dump dot,actionlabels`) in a fraction of the
    // time. CBAM_GRAPH_CHECKER=tlc dumps with TLC instead, as a second opinion.
    let tlc = std::env::var("CBAM_GRAPH_CHECKER").as_deref() == Ok("tlc");
    let tlc_args = [
        "-XX:+UseParallelGC",
        "-Xmx3g",
        "-Djava.io.tmpdir=<work>",
        "-cp",
        "<jar>",
        "tlc2.TLC",
        "-deadlock",
        "-workers",
        "auto",
        "-metadir",
        "<meta>",
        "-dump",
        "dot,actionlabels",
        "<dot>",
        "-config",
        config,
        module,
    ];
    let warpspec_args = [
        "check",
        "--cpu",
        // Compiled: about ten times the interpreter. 17 bits hold the 60,000 kg mass lot.
        "--cpu-backend",
        "jit",
        "--threads",
        "auto",
        "--quiet",
        "--no-deadlock",
        "--int-bits",
        "17",
        "--dump-dot",
        "<dot>",
        module,
        config,
    ];
    let args: &[&str] = if tlc { &tlc_args } else { &warpspec_args };
    let cache = (std::env::var("CBAM_NO_CACHE").as_deref() != Ok("1"))
        .then(|| cache_path(&jar, config, args));
    if let Some(hit) = cache.as_ref().filter(|p| p.is_file()) {
        eprintln!("{config}: cached graph");
        return read(hit);
    }

    let work = Work::new(config);
    // DOT only records operator names. Specialise the MC wrappers in a
    // private directory so each concrete input has a distinct operator.
    let status = Command::new("python3")
        .current_dir(repo().join("engine/tla"))
        .arg(labels_script())
        .args([module, config])
        .arg(&work.0)
        .status()
        .expect("label the bounded model");
    assert!(status.success(), "could not label {module}");
    let dot = work.0.join("graph.dot");
    let meta = work.0.join("meta");
    // TLC extracts standard modules such as Integers.tla into java.io.tmpdir.
    // Sharing that directory can race even when the two metadirs are distinct.
    let mut tmpdir = std::ffi::OsString::from("-Djava.io.tmpdir=");
    tmpdir.push(&work.0);
    // Keep only one 3 GiB JVM active per test process. Rust exploration
    // and reading the compact graphs can run in parallel.
    static JVM: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = tlc.then(|| JVM.lock().unwrap_or_else(|e| e.into_inner()));
    let program = if tlc {
        std::ffi::OsString::from("java")
    } else {
        warpspec().into_os_string()
    };
    let output = Command::new(program)
        .current_dir(&work.0)
        .args(args.iter().map(|arg| match *arg {
            "-Djava.io.tmpdir=<work>" => tmpdir.as_os_str(),
            "<jar>" => jar.as_os_str(),
            "<meta>" => meta.as_os_str(),
            "<dot>" => dot.as_os_str(),
            other => std::ffi::OsStr::new(other),
        }))
        .output()
        .expect("run the model checker (warpspec: scripts/fetch-tools.sh)");
    drop(guard);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("No error has been found"),
        "the model checker failed for {config}:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let graph = read(&dot);
    if let Some(path) = cache {
        // Never publish a partial file, or one built while inputs changed.
        assert_eq!(
            path,
            cache_path(&jar, config, args),
            "model inputs changed while running {config}"
        );
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::rename(&dot, path).unwrap();
    }
    graph
}
