// Optional foreground test worker. Smooth a synthetic grid on one visible
// device at a low duty cycle. Never access the network or change clock settings.
#include <cuda_runtime.h>
#include <chrono>
#include <csignal>
#include <cstdio>
#include <thread>
#include <utility>

static volatile std::sig_atomic_t stopping = 0;
static void request_stop(int) { stopping = 1; }

__global__ void smooth(const float *src, float *dst, int count) {
    int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= count) return;
    dst[i] = (i == 0 || i == count - 1) ? src[i] :
        (src[i - 1] + 2.0f * src[i] + src[i + 1]) * 0.25f;
}

#define CHECK(expr) do { auto result = (expr); if (result != cudaSuccess) { \
    std::fprintf(stderr, "%s\n", cudaGetErrorString(result)); return 1; \
} } while (0)

int main() {
    std::signal(SIGTERM, request_stop);
    std::signal(SIGINT, request_stop);
    int devices = 0;
    CHECK(cudaGetDeviceCount(&devices));
    if (devices != 1) return 2;
    CHECK(cudaSetDevice(0));
    constexpr int count = 96 * 1024 * 1024;
    constexpr auto bytes = count * sizeof(float);
    float *a = nullptr, *b = nullptr;
    CHECK(cudaMalloc(&a, bytes));
    CHECK(cudaMalloc(&b, bytes));
    CHECK(cudaMemset(a, 0, bytes));
    float seed = 1.0f;
    CHECK(cudaMemcpy(a + count / 2, &seed, sizeof(seed), cudaMemcpyHostToDevice));
    while (!stopping) {
        smooth<<<count / 256, 256>>>(a, b, count);
        CHECK(cudaDeviceSynchronize());
        std::swap(a, b);
        std::this_thread::sleep_for(std::chrono::milliseconds(120));
    }
    CHECK(cudaFree(b));
    CHECK(cudaFree(a));
    CHECK(cudaDeviceReset());
    return 0;
}
