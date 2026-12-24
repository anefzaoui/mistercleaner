# Defrag: how the section works

The design of the Defrag section ([#59](https://github.com/anefzaoui/mistercleaner/issues/59)). The
first step analyses a drive and works out what a defragmentation would do. **It moves nothing**, and
no code that moves a file exists yet. What moving will take is written at the end, as a design.

| Part | Where | Today |
|---|---|---|
| Reading Windows' answers, the figures, the map, the plan | `crates/defrag` (`mcl-defrag`): no call to Windows | built |
| The page | `crates/app/src/pages/defrag.rs` | built, on made-up drives |
| Asking a real drive | `Volume` in `crates/defrag/src/read.rs`, for the app's helper that runs as administrator | not built |
| Moving files, and Windows' retrim | below | not built |

The section is in the window only when the app is built with `--features defrag`. Without it nobody
sees it, and `--section defrag` names nothing.

## What is asked of Windows

All of it is documented, and works from Windows 7 on. Reading changes nothing.

| Fact | Call | Needs an administrator |
|---|---|---|
| Which clusters are in use | `FSCTL_GET_VOLUME_BITMAP` on the volume | yes |
| Where a file lies | `FSCTL_GET_RETRIEVAL_POINTERS` on the file | for other people's files and Windows' own |
| The file table's place and its zone (NTFS) | `FSCTL_GET_NTFS_VOLUME_DATA` | yes |
| File system, size, free space | `GetVolumeInformation`, `GetDiskFreeSpaceEx` | no |
| Hard disk or SSD | `IOCTL_STORAGE_QUERY_PROPERTY`, "seek penalty" | no |
| Marked for a check | `FSCTL_IS_VOLUME_DIRTY` | yes |

The page says that reading needs administrator rights before anything asks for them.

An answer is a buffer of bytes. `crates/defrag/src/raw.rs` decodes it and trusts none of it: a length
that doesn't fit, a negative number, an extent outside the drive or a run that goes backwards is an
error, never a guess. Windows may start an answer earlier than asked, and gives long ones in parts;
an answer that doesn't get any further ends the reading. A drive changes while it is read, so the map
and the bitmap can disagree. The plan therefore takes a cluster for free only when the bitmap says so
and no file read lies there.

## The figures

- **Fragment**: a run of a file's clusters that lie one after the other on the drive. Two extents that
  touch are one fragment. A hole (the part of a sparse or compressed file that has no place on the
  drive) is skipped and splits nothing.
- **Fragmented file**: two fragments or more. A file kept inside the file table has none.
- **Fragmentation of a drive**: the clusters of the fragmented files, as a share of the clusters of
  all files. Only files that may be moved count, on both sides, so a drive where everything that can
  be joined is joined shows 0 %. It is rounded to a whole percent, but never to 0 % while a
  fragmented file is left ("under 1 %") nor to 100 % while a whole one is.
- Files that can't be moved are counted apart, with how many of them are in pieces.
- **Free space**: its size, its number of runs and the largest run.

Windows' own percentage can be another one for the same drive: Microsoft has said that its tool
ignores fragments over 64 MB unless it is told otherwise. Here every fragment counts.

The first step reads each file's main content. Other streams of a file and the lists inside folders
are not read yet; their clusters show as "can't be moved" on the map.

## The map

Each block stands for the same number of clusters and shows the worst thing in it, in this order:
fragmented, can't be moved, the file table, whole, free. A cluster that is in use but belongs to no
file that was read counts as "can't be moved": nothing is known about it, so nothing would touch it.
A click on a block lists the fragmented files that lie in it.

## The plan

For each fragmented file, the largest first: the smallest free run that holds all of it. A run is used
once, what is left of it stays free for the next file, and space a move would set free is not counted
on. So each file is moved as a whole or not at all, and the order of the moves doesn't matter. Nothing
is planned into the zone NTFS keeps for its file table.

Some files stay where they are, each with its reason:

- the page file, the hibernation file and the swap file;
- NTFS' own files (`$MFT` and the others) and `System Volume Information`, where restore points are;
- what starts Windows: `bootmgr`, `BOOTNXT`, `\Boot`, `\EFI`, `ntldr`, and two other boot loaders'
  files that are found by their place on the drive (`grldr`, `ldlinux.sys`);
- a file Windows didn't let be read;
- a file larger than any free run.

No plan is made for:

| Drive | Why |
|---|---|
| an SSD | reading order costs it nothing, and each move wears it |
| a drive Windows doesn't call either | it may be an SSD |
| marked for a check | its tables may be wrong: `chkdsk` first |
| BitLocker is encrypting or decrypting it | both would move the same clusters |
| exFAT, ReFS and others | the first step keeps to NTFS, FAT and FAT32 |
| read-only, network, CD | nothing to move, or no such calls |

Under 15 % free space there is a plan with a warning: Microsoft names that share as what its own
tool needs to do the whole job.

## SSDs

The page explains why it offers no defragmentation, and shows **Optimize**: Windows' own retrim, which
tells the drive once more which blocks are free. It is off in this step. Later it starts
`defrag <drive> /L` with no window, or asks the Storage Management API. Windows 7 has no retrim: it
tells the drive when a file is deleted, so there the page says there is nothing to do.

Windows' own weekly job may still defragment an SSD about once a month, for its restore points. That
is Windows' decision; Mister Cleaner neither does it nor turns it off.

## Moving files: the design, not built

`FSCTL_MOVE_FILE` gives the file system one order: these clusters of this file go there. The file
system copies them, writes the new place into its own records and frees the old one. Other programs
can go on using the file. A build that does this needs all of the following first.

**One file, step by step**

1. Open the file by its id with the least access that works, sharing everything, without following a
   link. Compare the id with the analysis.
2. Read its extents again. Changed since the plan: leave it out and say so.
3. Read the bitmap at the target again. Not all free: look for another run, once.
4. Move it extent by extent, in pieces of a limited size, so that Cancel is heard between two pieces.
   A sparse or compressed file moves in units of 16 clusters. Its holes stay holes.
5. Read its extents after the move and compare. Different from the plan: stop with this file, count
   it as failed and never try it again in this run.

The bitmap is old the moment it is read. "The target is in use" is an ordinary answer, not a fault.

**What can go wrong**

| Danger | What it means | What the build must do |
|---|---|---|
| The power goes | NTFS writes its changes to a log first, so each single order is meant to be done or not done. FAT and FAT32 have no such log: there a cut can damage the file or the table. A drive's own cache can break either promise | pieces, never two orders at once; FAT drives only after a warning of their own; a warning on battery; power cuts in a virtual machine with every file's hash compared, before any person gets it |
| Restore points grow | a shadow copy keeps the old content of a block that is written over. Moving gigabytes can fill its space, and Windows then deletes the oldest restore points, or all | count the restore points and their space before; say what may be lost, with No preselected; move by distances that are a multiple of 16 KB, which Microsoft names as what keeps the growth down; stop when that space runs low |
| BitLocker | moving on an encrypted drive is ordinary; while it is being encrypted or decrypted it is not | ask its state right before the start and again during the run; stop when it changes |
| Pre-boot encryption of others | such a program can keep a file at a fixed place and find it without the file system. If it moves, the PC doesn't start | the list above doesn't know them yet. Moving stays off on a system drive until they are known, or found by their boot sector |
| A full drive | few runs are large enough; other programs run out of space during the work | warn under 15 %; keep a reserve of free space that no move may use; ask for the free space again after each file |
| A failing drive | a long read and write of everything can be its end | never start on a drive marked for a check, and stop at the first read or write error |
| A file that is found by its place | boot loaders, some copy protections | leave alone what a program protected (`MARK_HANDLE_PROTECT_CLUSTERS`): Windows refuses it, and that answer is final |
| Two at once | Windows' own weekly job on the same drive | don't start while it works; stop when it starts |

**There is no undo.** A file's old place is not worth going back to, and its content doesn't change.
The act can be stopped at any moment, and what was moved until then is whole. The question before the
start says both, names the drive and has No preselected.

**What it must show before it is turned on**, in virtual machines with Windows 7, 10 and 11: each
file has the same hash before and after; `chkdsk` finds nothing; Windows starts; the machine is
switched off in the middle, many times, and all of that still holds; restore points are counted before
and after. Then `DEFRAG` in `crates/app/src/abilities.rs` can become true.

## Sources

Microsoft's documentation, read on 24 December 2026:
[Defragmenting Files](https://learn.microsoft.com/en-us/windows/win32/fileio/defragmenting-files),
[FSCTL_MOVE_FILE](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_move_file),
[FSCTL_GET_VOLUME_BITMAP](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_get_volume_bitmap),
[FSCTL_GET_RETRIEVAL_POINTERS](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_get_retrieval_pointers),
[RETRIEVAL_POINTERS_BUFFER](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-retrieval_pointers_buffer),
[defrag](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/defrag);
on fragments over 64 MB, [its developers' notes of 2006](https://techcommunity.microsoft.com/blog/filecab/a-quick-note-about-defrag-exe-parameters-in-windows-vista/423318).
No code of another project is in this step.
