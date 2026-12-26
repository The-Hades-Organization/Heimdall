package dev.hades.heimdall.bridge;

interface IPrivilegedService {
    // Code reserved by Shizuku to end the process.
    void destroy() = 16777114;

    // Reads the folders of both games. Takes no path, name or option.
    // Returns the JSON of `Reply<Snapshot>`.
    String readSaves() = 1;

    // Lists the backups on this phone. Returns the JSON of `Reply<Backups>`.
    String backups() = 2;

    // Puts back a backup from that list; any other id is an error, never a
    // path. Returns the JSON of `Reply<Restored>`.
    String restore(String backupId) = 3;
}
