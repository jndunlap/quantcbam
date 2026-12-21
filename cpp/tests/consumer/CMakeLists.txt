# A program built against an installed quant_cbam package, as a user would: find_package only,
# no Rust, no source tree. scripts/package-cpp.sh builds and runs it, static and shared.
cmake_minimum_required(VERSION 3.21)
project(quant_cbam_consumer LANGUAGES CXX)

find_package(quant_cbam 0.1 CONFIG REQUIRED PATHS "${CMAKE_PREFIX_PATH}" NO_DEFAULT_PATH)
find_package(Threads REQUIRED)
enable_testing()

function(check_program target source)
    add_executable(${target} ${source})
    target_link_libraries(${target} PRIVATE quant_cbam::quant_cbam Threads::Threads)
    if(WIN32 AND QUANT_CBAM_SHARED)
        add_custom_command(TARGET ${target} POST_BUILD
            COMMAND "${CMAKE_COMMAND}" -E copy_if_different
                $<TARGET_RUNTIME_DLLS:${target}> $<TARGET_FILE_DIR:${target}>
            COMMAND_EXPAND_LISTS)
    endif()
    add_test(NAME ${target} COMMAND ${target})
endfunction()

check_program(consumer main.cpp)
check_program(interface_tests ../test_quant_cbam.cpp)
# Cover both language levels across the two installed-library builds.
if(QUANT_CBAM_SHARED)
    target_compile_features(interface_tests PRIVATE cxx_std_20)
endif()
