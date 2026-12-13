// Linux stdio adapter for the pinned DS Forever CascLib reader.
#include "CascLib.h"
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

char g_dsfCache[4096] = {};
char g_dsfNeed[4096] = {};
bool DsfReopenCached(HANDLE source, HANDLE * target);

static void error(const char *operation, DWORD code)
{
    const char *need = g_dsfNeed;
    size_t prefix = std::strlen(g_dsfCache);
    if (prefix && std::strncmp(need, g_dsfCache, prefix) == 0 && need[prefix] == '/')
        need += prefix + 1;
    std::printf("error %s (CASC %u)%s%s\n", operation, (unsigned)code,
                *need ? "; missing loose cache object " : "", need);
    std::fflush(stdout);
}

static bool extract(HANDLE storage, unsigned id)
{
    HANDLE file = nullptr;
    g_dsfNeed[0] = 0;
    const char *reason = "open by file data ID";
    if (!CascOpenFile(storage, CASC_FILE_DATA_ID(id), 0, CASC_OPEN_BY_FILEID | CASC_STRICT_DATA_CHECK, &file)) {
        error(reason, GetCascError());
        return true;
    }
    ULONGLONG size = 0;
    unsigned char key[16] = {};
    size_t needed = 0;
    std::vector<unsigned char> bytes;
    DWORD got = 0;
    DWORD code = 0;
    if (!CascGetFileSize64(file, &size)) {
        reason = "size";
        code = GetCascError();
    } else if (!size || size > 256ull * 1024 * 1024) {
        reason = "file size outside 1..256 MiB";
        code = ERROR_BAD_FORMAT;
    } else if (!CascGetFileInfo(file, CascFileContentKey, key, sizeof(key), &needed) || needed > sizeof(key)) {
        reason = "content key";
        code = ERROR_BAD_FORMAT;
    } else {
        bytes.resize((size_t)size);
        SetCascError(ERROR_SUCCESS);
        if (!CascReadFile(file, bytes.data(), (DWORD)size, &got) || got != size) {
            reason = "read; file not fully resident, damaged, or encrypted";
            code = GetCascError();
            if (!code) code = ERROR_HANDLE_EOF;
            HANDLE cached = nullptr;
            if (DsfReopenCached(file, &cached)) {
                ULONGLONG cachedSize = 0;
                if (CascGetFileSize64(cached, &cachedSize) && cachedSize == size &&
                    CascReadFile(cached, bytes.data(), (DWORD)size, &got) && got == size)
                    code = 0;
                CascCloseFile(cached);
            }
        }
    }
    CascCloseFile(file);
    if (code) {
        error(reason, code);
        return true;
    }
    std::printf("ok %u ", (unsigned)got);
    for (auto byte : key) std::printf("%02x", (unsigned)byte);
    std::putchar('\n');
    return std::fwrite(bytes.data(), 1, got, stdout) == got && std::fflush(stdout) == 0;
}

int main(int argc, char **argv)
{
    if (argc != 4 || std::strlen(argv[3]) >= sizeof(g_dsfCache) || std::strpbrk(argv[3], "\r\n")) {
        std::fprintf(stderr, "usage: respec-casc-read INSTALL LOCALE_MASK LOOSE_CACHE (empty disables)\n");
        return 2;
    }
    char *end = nullptr;
    unsigned long locale = std::strtoul(argv[2], &end, 10);
    if (!locale || locale > 0xfffffffful || *end) return 2;
    std::strcpy(g_dsfCache, argv[3]);
    CASC_OPEN_STORAGE_ARGS args = {};
    args.Size = sizeof(args);
    args.szLocalPath = argv[1];
    args.szCodeName = "wowf";
    args.dwLocaleMask = (DWORD)locale;
    args.dwFlags = *g_dsfCache ? CASC_FEATURE_ALLOW_DOWNLOAD : 0;
    HANDLE storage = nullptr;
    if (!CascOpenStorageEx(nullptr, &args, false, &storage)) {
        error("open WoW Forever storage", GetCascError());
        return 0; // Protocol error already delivered.
    }
    std::puts("ready");
    std::fflush(stdout);
    char request[64];
    bool ok = true;
    while (ok && std::fgets(request, sizeof(request), stdin)) {
        unsigned long id = std::strtoul(request, &end, 10);
        if (!id || id > 0xfffffffful || std::strcmp(end, "\n")) {
            g_dsfNeed[0] = 0;
            error("invalid file data ID", ERROR_BAD_FORMAT);
        } else {
            ok = extract(storage, (unsigned)id);
        }
    }
    CascCloseStorage(storage);
    return ok ? 0 : 1;
}
