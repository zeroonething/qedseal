cmake_minimum_required(VERSION 3.16)
project(shop C)

add_library(pricing src/clamp.c)
target_include_directories(pricing PUBLIC include)

enable_testing()
add_executable(clamp_test tests/clamp_test.c)
target_link_libraries(clamp_test pricing)
add_test(NAME clamp_test COMMAND clamp_test)
