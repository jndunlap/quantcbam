# quant_cbam for C++: the header-only wrapper in include/ and the Rust library it calls.
#
#   add_subdirectory(path/to/quantcbam/cpp)
#   target_link_libraries(app PRIVATE quant_cbam::quant_cbam)
#
# The Rust library (crate engine/crates/euets-c) is built with cargo as part of the build.
# Options:
#   QUANT_CBAM_SHARED   link libeuets_c as a shared library instead of statically (OFF)
#   QUANT_CBAM_TESTS    build the tests and the benchmark (ON when this is the top project)
#   QUANT_CBAM_CARGO    the cargo to run (found on the PATH)
#   QUANT_CBAM_INSTALL  add install rules, for cmake --install (ON when this is the top project)
#
# cmake --install puts the headers, both libraries and a package file under the prefix, so a
# program can use find_package(quant_cbam) with no Rust and no source tree:
# scripts/package-cpp.sh builds that package.
cmake_minimum_required(VERSION 3.16)
# The version is the engine's, from the Cargo workspace.
file(STRINGS "${CMAKE_CURRENT_LIST_DIR}/../engine/Cargo.toml" _qc_version_line
     REGEX "^version = \"[0-9]+\\.[0-9]+\\.[0-9]+\"" LIMIT_COUNT 1)
string(REGEX MATCH "[0-9]+\\.[0-9]+\\.[0-9]+" _qc_version "${_qc_version_line}")
project(quant_cbam VERSION ${_qc_version} LANGUAGES C CXX)

option(QUANT_CBAM_SHARED "Link the Rust library as a shared library" OFF)
if(CMAKE_SOURCE_DIR STREQUAL PROJECT_SOURCE_DIR)
    set(_qc_top ON)
else()
    set(_qc_top OFF)
endif()
option(QUANT_CBAM_TESTS "Build the quant_cbam tests and benchmark" ${_qc_top})
option(QUANT_CBAM_INSTALL "Add install rules for headers, libraries and the CMake package" ${_qc_top})

find_program(QUANT_CBAM_CARGO cargo HINTS "$ENV{HOME}/.cargo/bin" REQUIRED)

set(_qc_engine "${CMAKE_CURRENT_SOURCE_DIR}/../engine")
set(_qc_target_dir "${CMAKE_CURRENT_BINARY_DIR}/cargo")
set(_qc_out "${_qc_target_dir}/release")

if(WIN32)
    set(_qc_static "${_qc_out}/euets_c.lib")
    set(_qc_shared "${_qc_out}/euets_c.dll")
    set(_qc_implib "${_qc_out}/euets_c.dll.lib")
elseif(APPLE)
    set(_qc_static "${_qc_out}/libeuets_c.a")
    set(_qc_shared "${_qc_out}/libeuets_c.dylib")
else()
    set(_qc_static "${_qc_out}/libeuets_c.a")
    set(_qc_shared "${_qc_out}/libeuets_c.so")
endif()

file(GLOB_RECURSE _qc_rust_sources CONFIGURE_DEPENDS
     "${_qc_engine}/crates/*.rs" "${_qc_engine}/crates/*/Cargo.toml" "${_qc_engine}/crates/*.json")
set(_qc_outputs "${_qc_static}" "${_qc_shared}")
if(WIN32)
    list(APPEND _qc_outputs "${_qc_implib}")
endif()
set(_qc_fix_name "")
set(_qc_env "")
if(NOT WIN32 AND NOT APPLE)
    # Give the .so a soname, so a program records "libeuets_c.so" and not the path it was
    # linked from. Ignored for the static archive.
    set(_qc_env "${CMAKE_COMMAND}" -E env "RUSTFLAGS=-Clink-arg=-Wl,-soname,libeuets_c.so")
endif()
if(APPLE)
    # cargo sets the dylib's install name to its build path; make it @rpath/libeuets_c.dylib
    # so a program finds it next to itself or wherever its rpath says.
    set(_qc_fix_name COMMAND install_name_tool -id @rpath/libeuets_c.dylib "${_qc_shared}")
endif()
add_custom_command(
    OUTPUT ${_qc_outputs}
    COMMAND ${_qc_env} "${QUANT_CBAM_CARGO}" build --release --locked -p euets-c
            --manifest-path "${_qc_engine}/Cargo.toml" --target-dir "${_qc_target_dir}"
    ${_qc_fix_name}
    DEPENDS ${_qc_rust_sources} "${_qc_engine}/Cargo.toml" "${_qc_engine}/Cargo.lock"
    COMMENT "Building libeuets_c with cargo"
    VERBATIM)
if(QUANT_CBAM_INSTALL)
    # Installing needs the libraries even when nothing in this build links them.
    add_custom_target(quant_cbam_rust ALL DEPENDS ${_qc_outputs})
else()
    add_custom_target(quant_cbam_rust DEPENDS ${_qc_outputs})
endif()

if(QUANT_CBAM_SHARED)
    add_library(quant_cbam_engine SHARED IMPORTED GLOBAL)
    set_target_properties(quant_cbam_engine PROPERTIES IMPORTED_LOCATION "${_qc_shared}")
    if(WIN32)
        set_target_properties(quant_cbam_engine PROPERTIES IMPORTED_IMPLIB "${_qc_implib}")
    endif()
else()
    add_library(quant_cbam_engine STATIC IMPORTED GLOBAL)
    set_target_properties(quant_cbam_engine PROPERTIES IMPORTED_LOCATION "${_qc_static}")
    # What a Rust static library needs from the system (rustc --print native-static-libs).
    if(WIN32)
        set_target_properties(quant_cbam_engine PROPERTIES
            INTERFACE_LINK_LIBRARIES "ws2_32;userenv;bcrypt;ntdll;advapi32;kernel32")
    elseif(NOT APPLE)
        find_package(Threads REQUIRED)
        set_target_properties(quant_cbam_engine PROPERTIES
            INTERFACE_LINK_LIBRARIES "Threads::Threads;${CMAKE_DL_LIBS};m")
    endif()
endif()
add_dependencies(quant_cbam_engine quant_cbam_rust)

add_library(quant_cbam INTERFACE)
add_library(quant_cbam::quant_cbam ALIAS quant_cbam)
target_include_directories(quant_cbam INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_compile_features(quant_cbam INTERFACE cxx_std_17)
target_link_libraries(quant_cbam INTERFACE quant_cbam_engine)

if(QUANT_CBAM_TESTS)
    enable_testing()
    add_executable(quant_cbam_tests tests/test_quant_cbam.cpp)
    target_link_libraries(quant_cbam_tests PRIVATE quant_cbam::quant_cbam)
    add_executable(quant_cbam_bench bench/bench.cpp)
    target_link_libraries(quant_cbam_bench PRIVATE quant_cbam::quant_cbam)
    target_compile_features(quant_cbam_bench PRIVATE cxx_std_20)  # std::chrono calendar
    if(QUANT_CBAM_SHARED AND NOT WIN32)
        set_target_properties(quant_cbam_tests quant_cbam_bench PROPERTIES BUILD_RPATH "${_qc_out}")
    endif()
    add_test(NAME quant_cbam_tests COMMAND quant_cbam_tests)
    # The C header on its own, as C.
    add_executable(quant_cbam_c_header tests/c_header.c)
    set_target_properties(quant_cbam_c_header PROPERTIES C_STANDARD 99 C_STANDARD_REQUIRED ON)
    target_include_directories(quant_cbam_c_header PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/include")
    target_link_libraries(quant_cbam_c_header PRIVATE quant_cbam_engine)
    if(QUANT_CBAM_SHARED AND NOT WIN32)
        set_target_properties(quant_cbam_c_header PROPERTIES BUILD_RPATH "${_qc_out}")
    endif()
    add_test(NAME quant_cbam_c_header COMMAND quant_cbam_c_header)
endif()

if(QUANT_CBAM_INSTALL)
    include(GNUInstallDirs)
    include(CMakePackageConfigHelpers)
    install(FILES include/quant_cbam.h include/quant_cbam.hpp DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}")
    # Both libraries, whichever this build links: the package lets each program choose.
    install(FILES "${_qc_static}" DESTINATION "${CMAKE_INSTALL_LIBDIR}")
    if(WIN32)
        install(FILES "${_qc_shared}" DESTINATION "${CMAKE_INSTALL_BINDIR}")
        install(FILES "${_qc_implib}" DESTINATION "${CMAKE_INSTALL_LIBDIR}")
    else()
        install(FILES "${_qc_shared}" DESTINATION "${CMAKE_INSTALL_LIBDIR}")
    endif()
    set(_qc_cmake_dir "${CMAKE_INSTALL_LIBDIR}/cmake/quant_cbam")
    configure_package_config_file(cmake/quant_cbamConfig.cmake.in
        "${CMAKE_CURRENT_BINARY_DIR}/quant_cbamConfig.cmake"
        INSTALL_DESTINATION "${_qc_cmake_dir}"
        PATH_VARS CMAKE_INSTALL_INCLUDEDIR CMAKE_INSTALL_LIBDIR CMAKE_INSTALL_BINDIR)
    # Before 1.0 a minor version may change the interface: only the same minor matches.
    write_basic_package_version_file("${CMAKE_CURRENT_BINARY_DIR}/quant_cbamConfigVersion.cmake"
        COMPATIBILITY SameMinorVersion)
    install(FILES "${CMAKE_CURRENT_BINARY_DIR}/quant_cbamConfig.cmake"
                  "${CMAKE_CURRENT_BINARY_DIR}/quant_cbamConfigVersion.cmake"
            DESTINATION "${_qc_cmake_dir}")
    install(FILES ../LICENSE-APACHE ../LICENSE-MIT README.md DESTINATION "${CMAKE_INSTALL_DATADIR}/doc/quant_cbam")
endif()
