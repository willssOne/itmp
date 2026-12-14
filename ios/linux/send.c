// One invocation per song. VendDocuments exposes the app's Documents directory.
#include <libimobiledevice/house_arrest.h>
#include <libimobiledevice/installation_proxy.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void fail(const char *message) {
    fprintf(stderr, "%s\n", message);
    exit(1);
}

static const char *field(plist_t dict, const char *key) {
    plist_t value = plist_dict_get_item(dict, key);
    return value ? plist_get_string_ptr(value, NULL) : NULL;
}

int main(int argc, char **argv) {
    idevice_t device = NULL;
    instproxy_client_t proxy = NULL;
    plist_t apps = NULL;
    if (idevice_new(&device, NULL) ||
        instproxy_client_start_service(device, &proxy, "PearMusicUSB") ||
        instproxy_browse(proxy, NULL, &apps))
        fail("Connect one unlocked iPhone over USB and trust this PC.");
    instproxy_client_free(proxy);
    const char *bundle = NULL;
    for (uint32_t i = 0; i < plist_array_get_size(apps); i++) {
        plist_t app = plist_array_get_item(apps, i);
        const char *name = field(app, "CFBundleExecutable");
        const char *id = field(app, "CFBundleIdentifier");
        if (name && id && !strcmp(name, "PearMusic")) {
            if (bundle) fail("Multiple Pear Music installations found.");
            bundle = id;
        }
    }
    if (!bundle) fail("Install Pear Music on the iPhone first.");
    house_arrest_client_t house = NULL;
    plist_t result = NULL;
    afc_client_t afc = NULL;
    if (house_arrest_client_start_service(device, &house, "PearMusicUSB") ||
        house_arrest_send_command(house, "VendDocuments", bundle) ||
        house_arrest_get_result(house, &result) || !result ||
        plist_dict_get_item(result, "Error") ||
        afc_client_new_from_house_arrest_client(house, &afc))
        fail("Unlock the phone and install Pear Music 1.1 or later with file sharing enabled.");
    plist_free(apps);
    plist_free(result);
    if (argc == 1) return 0;
    int replace = argc == 4 && !strcmp(argv[3], "replace");
    if ((argc != 3 && !replace) || !argv[2][0] || strchr(argv[2], '/') || argv[2][0] == '.')
        fail("Invalid output filename.");
    FILE *source = fopen(argv[1], "rb");
    if (!source) fail("Cannot open source file.");
    afc_error_t status = afc_make_directory(afc, "/Documents/Music");
    if (status && status != AFC_E_OBJECT_EXISTS) fail("Cannot create the Music folder.");
    char dest[512], stage[128];
    if (snprintf(dest, sizeof dest, "/Documents/Music/%s", argv[2]) >= (int)sizeof dest)
        fail("Filename too long.");
    snprintf(stage, sizeof stage, "/Documents/Music/.pear-%ld.part", (long)getpid());
    char **info = NULL;
    status = afc_get_file_info(afc, dest, &info);
    if (!status && !replace) return 2;
    if (status != AFC_E_OBJECT_NOT_FOUND) fail("Cannot read the iPhone library.");
    uint64_t handle;
    if (afc_file_open(afc, stage, AFC_FOPEN_WRONLY, &handle)) fail("Cannot start transfer.");
    char buffer[65536];
    size_t count;
    int ok = 1;
    while ((count = fread(buffer, 1, sizeof buffer, source))) {
        uint32_t written = 0;
        if (afc_file_write(afc, handle, buffer, count, &written) || written != count) {
            ok = 0;
            break;
        }
    }
    if (ferror(source)) ok = 0;
    fclose(source);
    int closed = afc_file_close(afc, handle);
    if (!closed && ok && replace) afc_remove_path(afc, dest);
    if (closed || !ok || afc_rename_path(afc, stage, dest)) {
        afc_remove_path(afc, stage);
        fail("Transfer interrupted. Check the cable and free space.");
    }
    afc_client_free(afc);
    house_arrest_client_free(house);
    idevice_free(device);
    return 0;
}
