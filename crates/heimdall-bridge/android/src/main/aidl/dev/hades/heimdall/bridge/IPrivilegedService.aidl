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

    // Every save with what identifies its content. Returns the JSON of
    // `Reply<Catalog>`.
    String catalog() = 4;

    // Copies a save from that list to the outbox of the app. Returns the JSON of
    // `Reply<Parcel>`.
    String stage(String saveId) = 5;

    // Puts in place a parcel from the inbox of the app, if it carries that save
    // and the version it replaces still has the fingerprint `expected`; empty
    // stands for no save. Returns the JSON of `Reply<Restored>`.
    String install(String saveId, String parcelId, String expected) = 6;
}
