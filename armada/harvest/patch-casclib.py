"""Adapt DSF's upstream patch to read an existing cache, never to download or repair."""

from pathlib import Path
import sys

src = Path(sys.argv[1])


def replace(file, old, new):
    path = src / file
    raw = path.read_bytes()
    old, new = old.encode(), new.encode()
    if b"\r\n" in raw:
        old, new = (s.replace(b"\n", b"\r\n") for s in (old, new))
    if raw.count(old) != 1:
        raise SystemExit(f"unsupported CascLib source: {file}, anchor {old[:60]!r}")
    path.write_bytes(raw.replace(old, new))


replace("CascFiles.cpp", "DWORD FetchCascFile(\n    TCascStorage * hs,\n    LPCTSTR szRootPath,",
        "extern char g_dsfCache[];\nextern char g_dsfNeed[];\n\n"
        "DWORD FetchCascFile(\n    TCascStorage * hs,\n    LPCTSTR szRootPath,")
replace("CascFiles.cpp", """        // If this is not an online version, do nothing and return error
        if(!(hs->dwFeatures & CASC_FEATURE_ONLINE))
            return ERROR_FILE_NOT_FOUND;
""", """        // The local reader never calls CascLib's network path.
        if(g_dsfCache[0])
        {
            LocalPath.Create(g_dsfCache, GetSubFolder(PathType), NULL);
            LocalPath.AppendEKey(pbEKey);
            LocalPath.AppendString(szExtension, false);
            if(FileAlreadyExists(LocalPath))
                return ERROR_SUCCESS;
            if(!g_dsfNeed[0])
                CascStrCopy(g_dsfNeed, 4096, LocalPath);
        }
        return ERROR_FILE_NOT_FOUND;
""")
replace("CascOpenFile.cpp",
        "hf->bAllowDownloading  = (hs->dwFeatures & CASC_FEATURE_ONLINE)  ? true : false;",
        "hf->bAllowDownloading = (hs->dwFeatures & CASC_FEATURE_ALLOW_DOWNLOAD) != 0;")
replace("CascOpenStorage.cpp", """            dwErrCode = LoadDownloadManifest(hs);
            dwErrCode = (dwErrCode == ERROR_FILE_NOT_FOUND) ? ERROR_SUCCESS : dwErrCode;""", """            char dsfNeedBefore[4096];
            memcpy(dsfNeedBefore, g_dsfNeed, sizeof(dsfNeedBefore));
            dwErrCode = LoadDownloadManifest(hs);
            if(dwErrCode == ERROR_FILE_NOT_FOUND)
                memcpy(g_dsfNeed, dsfNeedBefore, sizeof(dsfNeedBefore));
            dwErrCode = (dwErrCode == ERROR_FILE_NOT_FOUND) ? ERROR_SUCCESS : dwErrCode;""")
replace("CascOpenStorage.cpp", "static DWORD LoadCascStorage(TCascStorage * hs, PCASC_OPEN_STORAGE_ARGS pArgs, LPCTSTR szMainFile, CBLD_TYPE BuildFileType, DWORD dwFeatures)",
        "extern char g_dsfNeed[];\n\nstatic DWORD LoadCascStorage(TCascStorage * hs, PCASC_OPEN_STORAGE_ARGS pArgs, LPCTSTR szMainFile, CBLD_TYPE BuildFileType, DWORD dwFeatures)")
replace("CascReadFile.cpp", "#ifdef CASCLIB_DEBUG\nstatic unsigned int table_16C57A8", """// Retry a partially resident local file using a separate loose copy.
extern char g_dsfCache[];
bool DsfReopenCached(HANDLE source, HANDLE * target)
{
    TCascFile * hf = TCascFile::IsValid(source);
    if(hf == NULL || hf->hs == NULL || !g_dsfCache[0] || hf->SpanCount != 1)
        return false;
    PCASC_CKEY_ENTRY entry = hf->pCKeyEntry;
    if(!(entry->Flags & CASC_CE_FILE_IS_LOCAL) || !CascIsValidMD5(entry->EKey))
        return false;
    CASC_PATH<TCHAR> path;
    CASC_ARCHIVE_INFO archive = {0};
    CPATH_TYPE type = (entry->Flags & CASC_CE_FILE_PATCH) ? PathTypePatch : PathTypeData;
    if(FetchCascFile(hf->hs, type, entry->EKey, NULL, path, &archive) != ERROR_SUCCESS ||
       CascIsValidMD5(archive.ArchiveKey) || !CascOpenLocalFile(path, CASC_STRICT_DATA_CHECK, target))
        return false;
    TCascFile * copy = TCascFile::IsValid(*target);
    if(copy != NULL && copy->hs == NULL)
        copy->hs = hf->hs->AddRef();
    return true;
}

#ifdef CASCLIB_DEBUG
static unsigned int table_16C57A8""")
replace("CascDecrypt.cpp", "    // Check if we know the key\n    pbKey = hs->KeyMap.FindKey(KeyName);",
        "    if(hs == NULL)\n        return ERROR_FILE_ENCRYPTED;\n    pbKey = hs->KeyMap.FindKey(KeyName);")
replace("common/FileStream.cpp", "        handle = open(szFileName, oflag | O_LARGEFILE);",
        "        handle = open(szFileName, (oflag == O_RDWR ? O_RDONLY : oflag) | O_LARGEFILE);")
