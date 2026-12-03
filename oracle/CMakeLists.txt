# cmark_oracle: cmark-gfm at tdesktop's pin, built from the submodule, with a
# main that prints the parsed tree the way the Rust engine prints it.
cmake_minimum_required(VERSION 3.16)
project(tmarkdown_oracle C)

set(CMARK_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/cmark-gfm" CACHE PATH "cmark-gfm checkout")

# cmark-gfm asks for CMake 3.0, which CMake 4 refuses without this floor.
set(CMAKE_POLICY_VERSION_MINIMUM 3.5)
set(CMARK_TESTS OFF CACHE BOOL "" FORCE)
set(CMARK_SHARED OFF CACHE BOOL "" FORCE)
set(CMARK_STATIC ON CACHE BOOL "" FORCE)
set(CMARK_LIB_FUZZER OFF CACHE BOOL "" FORCE)
add_subdirectory(${CMARK_ROOT} cmark-gfm EXCLUDE_FROM_ALL)

add_executable(cmark_oracle oracle_main.c)
target_compile_definitions(cmark_oracle PRIVATE
    CMARK_GFM_STATIC_DEFINE
    CMARK_GFM_EXTENSIONS_STATIC_DEFINE)
target_include_directories(cmark_oracle PRIVATE
    ${CMARK_ROOT}/src
    ${CMARK_ROOT}/extensions
    ${CMAKE_CURRENT_BINARY_DIR}/cmark-gfm/src
    ${CMAKE_CURRENT_BINARY_DIR}/cmark-gfm/extensions)
target_link_libraries(cmark_oracle PRIVATE
    libcmark-gfm-extensions_static
    libcmark-gfm_static)

# cmark_util_oracle: calls the character class, UTF-8 and HTML entity
# functions directly, for the Rust ports of them.
add_executable(cmark_util_oracle util_oracle.c)
target_compile_definitions(cmark_util_oracle PRIVATE
    CMARK_GFM_STATIC_DEFINE
    CMARK_GFM_EXTENSIONS_STATIC_DEFINE)
target_include_directories(cmark_util_oracle PRIVATE
    ${CMARK_ROOT}/src
    ${CMARK_ROOT}/extensions
    ${CMAKE_CURRENT_BINARY_DIR}/cmark-gfm/src
    ${CMAKE_CURRENT_BINARY_DIR}/cmark-gfm/extensions)
target_link_libraries(cmark_util_oracle PRIVATE
    libcmark-gfm-extensions_static
    libcmark-gfm_static)

# tmarkdown_abi_check: the engine through include/tmarkdown.h, printing what
# cmark_oracle prints. Built when TMARKDOWN_C_LIBRARY names the tmarkdown_c
# static library (cargo build --release -p tmarkdown-c).
set(TMARKDOWN_C_LIBRARY "" CACHE FILEPATH "The tmarkdown_c static library")
if (TMARKDOWN_C_LIBRARY)
    add_executable(tmarkdown_abi_check abi_main.c)
    target_include_directories(tmarkdown_abi_check PRIVATE
        ${CMAKE_CURRENT_SOURCE_DIR}/../include)
    target_link_libraries(tmarkdown_abi_check PRIVATE ${TMARKDOWN_C_LIBRARY})
    if (WIN32)
        target_link_libraries(tmarkdown_abi_check PRIVATE
            kernel32 ntdll userenv ws2_32 dbghelp)
    else()
        target_link_libraries(tmarkdown_abi_check PRIVATE pthread dl m)
    endif()
endif()
