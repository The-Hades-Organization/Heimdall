package dev.hades.heimdall.bridge;

interface IPrivilegedService {
    // Code reserved by Shizuku to end the process.
    void destroy() = 16777114;

    // Reads the folders of both games. Takes no path, name or option.
    // Returns the JSON of `Reply<Snapshot>`.
    String readSaves() = 1;
}
