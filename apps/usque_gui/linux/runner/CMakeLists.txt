cmake_minimum_required(VERSION 3.13)
project(runner LANGUAGES CXX)

# Define the application target. To change its name, change BINARY_NAME in the
# top-level CMakeLists.txt, not the value here, or `flutter run` will no longer
# work.
#
# Any new source files that you add to the application should be added here.
add_executable(${BINARY_NAME}
  "main.cc"
  "my_application.cc"
  "engine_bridge.cc"
  "async_engine_connection.cc"
  "unix_engine_socket.cc"
  "desktop_shell.cc"
  "preferences_writer.cc"
  "linux_preferences_store.cc"
  "startup_observation.cc"
  "firefox_signin.cc"
  "proton_verification.cc"
  "${FLUTTER_MANAGED_DIR}/generated_plugin_registrant.cc"
)

# Apply the standard set of build settings. This can be removed for applications
# that need different build settings.
apply_standard_settings(${BINARY_NAME})
target_compile_features(${BINARY_NAME} PRIVATE cxx_std_17)

# Add preprocessor definitions for the application ID.
add_definitions(-DAPPLICATION_ID="${APPLICATION_ID}")
string(REGEX REPLACE "[+].*$" "" USQUE_VERSION "${FLUTTER_VERSION}")
target_compile_definitions(${BINARY_NAME} PRIVATE USQUE_VERSION="${USQUE_VERSION}")
# Keep the runner buildable with Ubuntu 22.04's GLib, even on newer hosts.
target_compile_definitions(${BINARY_NAME} PRIVATE
  GLIB_VERSION_MIN_REQUIRED=GLIB_VERSION_2_72
  GLIB_VERSION_MAX_ALLOWED=GLIB_VERSION_2_72
)
if(USQUE_PREVIEW)
  target_compile_definitions(${BINARY_NAME} PRIVATE USQUE_PREVIEW=1)
endif()

# Add dependency libraries. Add any application-specific dependencies here.
target_link_libraries(${BINARY_NAME} PRIVATE flutter)
target_link_libraries(${BINARY_NAME} PRIVATE PkgConfig::GTK ${CMAKE_DL_LIBS})

target_include_directories(${BINARY_NAME} PRIVATE "${CMAKE_SOURCE_DIR}")

# GTK 3 builds without xdg-activation support still expose their Wayland
# surface. Generate private protocol bindings in the build directory only.
pkg_check_modules(GTK_WAYLAND QUIET gtk+-wayland-3.0)
if(GTK_WAYLAND_FOUND)
  pkg_check_modules(WAYLAND_CLIENT REQUIRED IMPORTED_TARGET wayland-client)
  pkg_get_variable(WAYLAND_PROTOCOLS_DIR wayland-protocols pkgdatadir)
  find_program(WAYLAND_SCANNER wayland-scanner)
  set(activation_xml "${WAYLAND_PROTOCOLS_DIR}/staging/xdg-activation/xdg-activation-v1.xml")
  if(WAYLAND_SCANNER AND EXISTS "${activation_xml}")
    enable_language(C)
    set(activation_header "${CMAKE_CURRENT_BINARY_DIR}/xdg-activation-v1-client.h")
    set(activation_code "${CMAKE_CURRENT_BINARY_DIR}/xdg-activation-v1.c")
    add_custom_command(OUTPUT "${activation_header}" "${activation_code}"
      COMMAND "${WAYLAND_SCANNER}" client-header "${activation_xml}" "${activation_header}"
      COMMAND "${WAYLAND_SCANNER}" private-code "${activation_xml}" "${activation_code}"
      DEPENDS "${activation_xml}"
      VERBATIM)
    target_sources(${BINARY_NAME} PRIVATE "${activation_header}" "${activation_code}")
    target_include_directories(${BINARY_NAME} PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
    target_link_libraries(${BINARY_NAME} PRIVATE PkgConfig::WAYLAND_CLIENT)
    target_compile_definitions(${BINARY_NAME} PRIVATE USQUE_XDG_ACTIVATION=1)
  endif()
endif()

# Workstation-safe native IPC tests: sockets live only in a temporary directory.
add_executable(usque_linux_socket_test EXCLUDE_FROM_ALL
  "unix_engine_socket_test.cc" "unix_engine_socket.cc")
apply_standard_settings(usque_linux_socket_test)

add_executable(usque_proton_verification_test EXCLUDE_FROM_ALL
  "../../native/proton_verification_test.cc")
apply_standard_settings(usque_proton_verification_test)
target_compile_features(usque_proton_verification_test PRIVATE cxx_std_17)

add_executable(usque_proton_resource_test EXCLUDE_FROM_ALL "proton_resource_test.cc")
apply_standard_settings(usque_proton_resource_test)
target_compile_features(usque_proton_resource_test PRIVATE cxx_std_17)
target_link_libraries(usque_proton_resource_test PRIVATE flutter PkgConfig::GTK ${CMAKE_DL_LIBS})

add_executable(usque_linux_preferences_test EXCLUDE_FROM_ALL
  "preferences_writer_test.cc" "preferences_writer.cc")
apply_standard_settings(usque_linux_preferences_test)
target_compile_features(usque_linux_preferences_test PRIVATE cxx_std_17)
target_link_libraries(usque_linux_preferences_test PRIVATE PkgConfig::GTK)

add_executable(usque_linux_startup_io_test EXCLUDE_FROM_ALL
  "startup_io_test.cc" "async_engine_connection.cc" "unix_engine_socket.cc"
  "linux_preferences_store.cc" "preferences_writer.cc")
apply_standard_settings(usque_linux_startup_io_test)
target_compile_features(usque_linux_startup_io_test PRIVATE cxx_std_17)
target_link_libraries(usque_linux_startup_io_test PRIVATE PkgConfig::GTK)

add_executable(usque_nm_dns_fixture EXCLUDE_FROM_ALL "nm_dns_fixture.cc")
apply_standard_settings(usque_nm_dns_fixture)
target_link_libraries(usque_nm_dns_fixture PRIVATE PkgConfig::GTK)
