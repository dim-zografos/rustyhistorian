# RustyHistorian desktop preview

[Project overview](../README.md) · [Recording rules](#choose-when-to-record) · [Sample inspection](#check-the-original-reading) · [Retention](#review-retention-before-changing-it) · [Backups](#take-a-backup-while-recording)

These nine screenshots show the **RC2 development build** of RustyHistorian Administration on Windows, connected to a local historian with synthetic tags. The [RC1 downloads](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.1) include the embedded console. The [RC2 packages](release/rc2.md) include native Administration. See the [installed results](release/installed-rc2.md#tagged-packages) for platform coverage.

## Check the service

Start with **Overview**. A reachable service has returned an authenticated response. Check the writer separately to see whether it is ready to accept new measurements. The counters cover the current process lifetime, so a recently restarted service can show zero new observations even when its archive contains data.

![Overview with a reachable service, a ready native WAL writer, recording counters and free space](images/desktop.png)

## Find the tags for a source

In this example, source 2 supplies a boiler's operating mode, steam flow and temperature. **Data sources** groups active tags by their source ID. This list describes the tag catalogue. Use the collector's own diagnostics to check its connection.

![Four synthetic sources grouped by tag name and active tag count](images/desktop-sources.png)

Open the boiler source or search for `Boiler` in **Tags**. The mode is text, temperature is a floating-point value in °C and steam flow is a floating-point value in kg/h. A tag keeps the same numeric ID through a rename.

![Tag table with fourteen synthetic process signals, their types, units, sources and revisions](images/desktop-tags.png)

## Choose when to record

Open **Properties** for `Boiler.SteamFlow`. The preview lets an authorized tag administrator choose All, Cyclic, On Change, Absolute Delta or Percentage Delta. The collector must use the live recording interface for these rules to apply. Ordinary batch writes, backfills and authorized corrections bypass selection.

![Steam flow properties with a 0.5 percent delta, a range from 0 to 1200 kg/h and a 60000 ms heartbeat](images/desktop-properties.png)

Here, 0.5% of the 0–1,200 kg/h engineering range is **6 kg/h**. The comparison uses the last recorded live value. For example, with good quality throughout and no forced readings, a collector could send the following sequence.

| Elapsed time | Reading | Decision |
|---|---:|---|
| 0 s | 600 kg/h | Record the first reading. |
| 10 s | 604 kg/h | Filter the 4 kg/h change. |
| 20 s | 606 kg/h | Filter a change exactly at the threshold. |
| 30 s | 607 kg/h | Record the 7 kg/h change and update the baseline. |
| 95 s | 607 kg/h | Record the next real sample after the 60-second heartbeat falls due. |

The service never fills a silent interval with invented readings. A quality transition, reconnect or explicit force can select a reading even when its value is unchanged. A filtered response carries no measurement receipt.

## Check the original reading

Select **Sample inspection** and enter a tag ID and a UTC time range. Both columns use the same committed view. The eight samples below match because no correction applies. For an example with changed values, see the [RC1 pressure comparison](images/history.png).

![Reader comparing eight identical ORIGINAL and LATEST flow readings with timestamps, quality, source and commit sequence](images/desktop-history.png)

## Review retention before changing it

The operator can inspect free space, the recovery reserve, archive size and pending archive work. In this example the whole historian keeps ten calendar years of data by UTC event time. Saving a draft leaves the active configuration unchanged. Back up the store, review the cutoff, apply the configuration and restart the service. Extending retention later cannot recover expired readings.

![Storage and retention with a ten-year global setting and a separate draft action](images/desktop-storage.png)

## Take a backup while recording

A backup identity can request a named capture of the catalogue, archive and recovery state while the service continues to run. Restore offline into a fresh directory and verify both history and configuration before switching over. See the [backup and recovery protocol](design/backup-restore.md).

![Backup request form and reminder to verify a separate restored copy](images/desktop-backup.png)

## Connect on this computer

The desktop client opens the user's local profile automatically. First launch without a profile shows **Set up local access**. The service runs independently when the window closes.

![First launch with a local profile file picker](images/desktop-setup.png)

**Settings** shows the local endpoint and configured certificate roles. Each operation still requires permission from the service. The loopback ports in this tour belong to temporary test sessions.

![Settings with local HTTPS, role-specific identities, archive interval and query timeout](images/desktop-settings.png)

[Back to the README](../README.md) · [API and permissions](design/api-v2.md) · [Project artwork and licensing](../assets/README.md)
