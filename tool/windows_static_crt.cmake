# cmake-rs defers compiler discovery to the toolchain. Use vcvars' cl.exe
# even when libclang's directory also contains a standalone clang.exe.
set(CMAKE_C_COMPILER cl.exe)
set(CMAKE_CXX_COMPILER cl.exe)

# Native release libraries linked into Rust binaries must use the same CRT.
set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreaded")

# The pinned BoringSSL project predates CMP0091. Its project() initializes
# /MD *after* cmake-rs supplies -MT. Adjust the inherited flags before targets
# are added, without replacing the compiler's optimization or SDK settings.
set(CMAKE_PROJECT_BoringSSL_INCLUDE "${CMAKE_CURRENT_LIST_FILE}")
if(MSVC AND PROJECT_NAME STREQUAL "BoringSSL")
    foreach(lang C CXX)
        string(REPLACE "/MD" "/MT" CMAKE_${lang}_FLAGS_RELEASE "${CMAKE_${lang}_FLAGS_RELEASE}")
    endforeach()
endif()
