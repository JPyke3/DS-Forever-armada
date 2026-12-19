#include "protocol.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

static void test_config(void) {
    const unsigned char valid[] =
        "54321\n000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\n";
    unsigned short port = 0;
    unsigned char nonce[BRIDGE_NONCE_SIZE] = {0};
    char region[BRIDGE_REGION_SIZE] = "XX";
    char account[BRIDGE_ACCOUNT_LIMIT + 1] = "STALE";
    assert(bridge_parse_config(valid, sizeof(valid) - 1, &port, nonce, region, account));
    assert(port == 54321);
    for (size_t i = 0; i < sizeof(nonce); i++) assert(nonce[i] == i);
    assert(region[0] == 0 && account[0] == 0);
    for (size_t length = 0; length < sizeof(valid) - 1; length++)
        assert(!bridge_parse_config(valid, length, &port, nonce, region, account));
    assert(!bridge_parse_config(valid, sizeof(valid), &port, nonce, region, account));
    unsigned char malformed[sizeof(valid)];
    memcpy(malformed, valid, sizeof(valid));
    malformed[0] = 'x';
    assert(!bridge_parse_config(malformed, sizeof(valid) - 1, &port, nonce, region, account));
    memcpy(malformed, valid, sizeof(valid));
    memcpy(malformed, "65536", 5);
    assert(!bridge_parse_config(malformed, sizeof(valid) - 1, &port, nonce, region, account));
    memcpy(malformed, "00000", 5);
    assert(!bridge_parse_config(malformed, sizeof(valid) - 1, &port, nonce, region, account));
    memcpy(malformed, valid, sizeof(valid));
    malformed[10] = 'g';
    assert(!bridge_parse_config(malformed, sizeof(valid) - 1, &port, nonce, region, account));
    memcpy(malformed, valid, sizeof(valid));
    malformed[sizeof(valid) - 2] = '\r';
    assert(!bridge_parse_config(malformed, sizeof(valid) - 1, &port, nonce, region, account));
    const unsigned char with_account[] =
        "54321\n000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\nEU\nLELLON\n";
    assert(bridge_parse_config(with_account, sizeof(with_account) - 1, &port, nonce, region, account));
    assert(strcmp(region, "EU") == 0);
    assert(strcmp(account, "LELLON") == 0);
    const unsigned char with_spaces[] =
        "54321\n000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\nUS\nMy Account\n";
    assert(bridge_parse_config(with_spaces, sizeof(with_spaces) - 1, &port, nonce, region, account));
    assert(strcmp(region, "US") == 0);
    assert(strcmp(account, "My Account") == 0);
    const unsigned char bad_region[] =
        "54321\n000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\neu\nLELLON\n";
    const unsigned char empty_account[] =
        "54321\n000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\nEU\n\n";
    const unsigned char no_trailing_lf[] =
        "54321\n000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\nEU\nLELLON";
    const unsigned char region_only[] =
        "54321\n000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\nEU\n";
    assert(!bridge_parse_config(bad_region, sizeof(bad_region) - 1, &port, nonce, region, account));
    assert(!bridge_parse_config(empty_account, sizeof(empty_account) - 1, &port, nonce, region, account));
    assert(!bridge_parse_config(no_trailing_lf, sizeof(no_trailing_lf) - 1, &port, nonce, region, account));
    assert(!bridge_parse_config(region_only, sizeof(region_only) - 1, &port, nonce, region, account));
    port = 9000;
    memset(nonce, 0xa5, sizeof(nonce));
    strcpy(region, "EU");
    strcpy(account, "LELLON");
    assert(!bridge_parse_config(malformed, sizeof(valid) - 1, &port, nonce, region, account));
    assert(port == 9000);
    for (size_t i = 0; i < sizeof(nonce); i++) assert(nonce[i] == 0xa5);
    assert(strcmp(region, "EU") == 0 && strcmp(account, "LELLON") == 0);
    assert(!bridge_parse_config(NULL, 71, &port, nonce, region, account));
}

static void test_frames_and_tokens(void) {
    unsigned char bytes[4];
    const uint32_t values[] = {0, 1, 255, 256, 65535, 65536, 0x12345678, UINT32_MAX};
    for (size_t i = 0; i < sizeof(values) / sizeof(values[0]); i++) {
        bridge_encode_length(values[i], bytes);
        assert(bridge_decode_length(bytes) == values[i]);
    }
    bridge_encode_length(0x12345678, bytes);
    assert(bytes[0] == 0x12 && bytes[1] == 0x34 && bytes[2] == 0x56 && bytes[3] == 0x78);
    unsigned char token[BRIDGE_TOKEN_LIMIT + 1];
    memset(token, 'x', sizeof(token));
    assert(!bridge_printable_token(token, 0));
    assert(bridge_printable_token(token, 1));
    assert(bridge_printable_token(token, BRIDGE_TOKEN_LIMIT));
    assert(!bridge_printable_token(token, sizeof(token)));
    for (unsigned int c = 0; c <= 255; c++) {
        token[0] = (unsigned char)c;
        assert(bridge_printable_token(token, 1) == (c >= 32 && c < 127));
    }
    unsigned char a[BRIDGE_NONCE_SIZE] = {0}, b[BRIDGE_NONCE_SIZE] = {0};
    assert(bridge_equal_nonce(a, b));
    for (size_t i = 0; i < sizeof(b); i++) {
        b[i] = 1;
        assert(!bridge_equal_nonce(a, b));
        b[i] = 0;
    }
}

static void test_arguments(void) {
    wchar_t command[256] = {0};
    assert(bridge_append_argument(command, 256, L"C:\\WoW Forever\\Wow-ARM64.exe"));
    assert(bridge_append_argument(command, 256, L"-launcherlogin"));
    assert(bridge_append_argument(command, 256, L"-uid"));
    assert(bridge_append_argument(command, 256, L"G:\\_forever_\\Wow-arm64.exe"));
    assert(wcscmp(command, L"\"C:\\WoW Forever\\Wow-ARM64.exe\" -launcherlogin -uid G:\\_forever_\\Wow-arm64.exe") == 0);
    command[0] = 0;
    assert(bridge_append_argument(command, 256, L""));
    assert(bridge_append_argument(command, 256, L"trailing\\"));
    assert(bridge_append_argument(command, 256, L"say\"hello"));
    assert(wcscmp(command, L"\"\" trailing\\ \"say\\\"hello\"") == 0);
    command[0] = 0;
    assert(bridge_append_argument(command, 256, L"\\\""));
    assert(wcscmp(command, L"\"\\\\\\\"\"") == 0);
    wchar_t exact[5] = {0};
    assert(bridge_append_argument(exact, 5, L"a\t"));
    wchar_t plain[3] = {0};
    assert(bridge_append_argument(plain, 3, L"ab"));
    wchar_t short_plain[3] = {0};
    assert(!bridge_append_argument(short_plain, 3, L"abc"));
    wchar_t guarded[5] = {0, 0, 0, 0, L'X'};
    assert(!bridge_append_argument(guarded, 4, L"abcd"));
    assert(guarded[4] == L'X');
    wchar_t unterminated[2] = {L'x', L'x'};
    assert(!bridge_append_argument(unterminated, 2, L"a"));
}

int main(void) {
    test_config();
    test_frames_and_tokens();
    test_arguments();
    puts("Session bridge protocol tests passed");
    return 0;
}
