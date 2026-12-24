# Tweaks that do nothing, or do harm

Many tools and videos offer these to make Windows faster. Mister Cleaner doesn't, and this page says
why, each with its source. If you come from another tool and miss one, look here first. What is
planned instead is in [Debloat: where everything goes](debloat.md).

A tweak is offered only when Microsoft documents what it does, or somebody published a measurement
and how it was made. Know a measurement that proves a line here wrong? Open an issue with it.

## Memory

| Tweak | Why it isn't offered | Source |
|---|---|---|
| Memory cleaners ("free up RAM", emptying the standby list or working sets) | They push programs' memory out. Windows has to bring it back when the program needs it, from disk if it is no longer in memory. Unused memory does no work | Microsoft: [EmptyWorkingSet](https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-emptyworkingset), [Working set](https://learn.microsoft.com/en-us/windows/win32/memory/working-set) |
| Turning the page file off | When memory runs out, programs and Windows can freeze or crash. Windows also needs the file to save a crash dump | Microsoft: [Introduction to the page file](https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/introduction-to-the-page-file) |
| Clearing the page file at shutdown (`ClearPageFileAtShutdown`) | It is a security setting, against someone reading the file from another system. It makes nothing faster | Microsoft: [Clear virtual memory pagefile](https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-10/security/threat-protection/security-policy-settings/shutdown-clear-virtual-memory-pagefile) |
| `LargeSystemCache` | It is for file servers: it takes memory away from programs | Microsoft: [LargeSystemCache](https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-server-2003/cc784562(v=ws.10)) |
| `DisablePagingExecutive` | It keeps drivers and the kernel in memory. Microsoft calls it useful when debugging drivers, and names no gain for others | Microsoft: [DisablePagingExecutive](https://learn.microsoft.com/en-us/previous-versions/windows/it-pro/windows-2000-server/cc959492(v=technet.10)) |
| Putting services back together (`SvcHostSplitThresholdInKB`) | It saves some memory, but one service that crashes takes others down with it. Windows splits them for that reason | Microsoft: [Service host grouping](https://learn.microsoft.com/en-us/windows/application-management/svchost-service-refactoring) |

## Timers and the processor

| Tweak | Why it isn't offered | Source |
|---|---|---|
| Timer resolution tools (0.5 ms) | Since Windows 10 2004 a program's request no longer changes the timer for all programs. A finer timer can also make the whole PC slower and stop it from saving power | Microsoft: [timeBeginPeriod](https://learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timebeginperiod); measured by Bruce Dawson: [The great rule change](https://randomascii.wordpress.com/2020/10/04/windows-timer-resolution-the-great-rule-change/) |
| `bcdedit` with `useplatformclock`, `useplatformtick` or `disabledynamictick` | They force another clock on Windows. Microsoft's page lists them for driver developers and promises no speed, and we found no measurement with its method | Microsoft: [BCDEdit /set](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/bcdedit--set) |
| "Use all processor cores" (`numproc`, in msconfig) | Windows uses all of them already. The setting can only make it use fewer | Microsoft: [BCDEdit /set](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/bcdedit--set) |
| `SystemResponsiveness` = 0 | Windows reads any value below 10 as 20, which is the default | Microsoft: [Multimedia Class Scheduler Service](https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service) |

## Network

| Tweak | Why it isn't offered | Source |
|---|---|---|
| Turning TCP autotuning off, or tables of "best" TCP values | Autotuning fits the receive window to the connection. With the old fixed window, a 1 Gbps connection with 10 ms delay reaches 51 Mbps | Microsoft: [Network adapter performance tuning](https://learn.microsoft.com/en-us/windows-server/networking/technologies/network-subsystem/net-sub-performance-tuning-nics) |
| `TcpAckFrequency` and "turn off Nagle" | It sends more small packets. Microsoft doesn't recommend changing it without careful study of the network | Microsoft: [Controlling TCP acknowledgments](https://learn.microsoft.com/en-us/troubleshoot/windows-server/networking/registry-entry-control-tcp-acknowledgment-behavior) |
| "Windows keeps 20 % of your bandwidth" (`NonBestEffortLimit`) | It keeps nothing back by itself. The value limits what programs that ask for a reservation may reserve together | Microsoft: [QoS Packet Scheduler policy](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-qos) |
| `NetworkThrottlingIndex` | It counts only while sound or video plays. The limit, 10 packets per millisecond, was about 15 MB/s when it was made and keeps playback from stuttering. We found no measurement on today's Windows | Mark Russinovich: [Multimedia playback and network throughput](https://learn.microsoft.com/en-us/archive/blogs/markrussinovich/vista-multimedia-playback-and-network-throughput) |
| Turning IPv6 off | Microsoft advises against it: parts of Windows may stop working. The often copied value `0xffffffff` also delays every start by 5 seconds. Preferring IPv4 is the way Microsoft recommends, and that one is planned | Microsoft: [Configure IPv6](https://learn.microsoft.com/en-us/troubleshoot/windows-server/networking/configure-ipv6-in-windows) |
| `EnableLLTDIO` = 0 and `EnableRspndr` = 0 | Switched off, these policies only bring back Windows' default. Our switch for network mapping turns the policies on and forbids each network | Microsoft: [Link-layer topology policies](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-linklayertopologydiscovery) |

## Disks and files

| Tweak | Why it isn't offered | Source |
|---|---|---|
| Turning Prefetch or SysMain (Superfetch) off, or emptying the Prefetch folder | Windows uses them to start faster. Microsoft restarts a PC six times before it measures a start, so that they have learned it | Microsoft: [Evaluate fast startup](https://learn.microsoft.com/en-us/windows-hardware/test/wpt/optimizing-performance-and-responsiveness-exercise-1) |
| Turning TRIM off | Windows then no longer tells an SSD which space is free. Only a few devices are faster without it | Microsoft: [fsutil behavior](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/fsutil-behavior) |
| Turning drive optimization off for SSDs | On an SSD it sends TRIM again, which is needed, and defragments only where that helps | Scott Hanselman, with Microsoft's storage team: [Does Windows defragment your SSD?](https://www.hanselman.com/blog/the-real-and-complete-story-does-windows-defragment-your-ssd) |
| More memory for NTFS (`memoryusage` = 2) | It can help a PC that opens and closes very many files, and takes that memory from everything else | Microsoft: [fsutil behavior](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/fsutil-behavior) |
| Making the search index build at full speed (`DisableBackoff`) | Windows then keeps indexing at full speed while you work | Microsoft: [Search policies](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-search) |

## Games

| Tweak | Why it isn't offered | Source |
|---|---|---|
| Turning full-screen optimizations off for all games | Microsoft's data shows equal speed for almost all players. For one game with a problem, Windows has the setting in that program's properties | Microsoft: [Demystifying full-screen optimizations](https://devblogs.microsoft.com/directx/demystifying-full-screen-optimizations/) |
| Forcing hardware-accelerated GPU scheduling through the registry | Microsoft documents Windows' own switch in the graphics settings, not the registry value, which depends on the card and its driver | Microsoft: [Hardware accelerated GPU scheduling](https://devblogs.microsoft.com/directx/hardware-accelerated-gpu-scheduling/) |

## Starting and shutting down

| Tweak | Why it isn't offered | Source |
|---|---|---|
| Ending programs at once at shutdown (`AutoEndTasks`, `WaitToKillAppTimeout`, `HungAppTimeout`) | Windows waits so that programs can save. Cut that short and unsaved work can be lost | Microsoft: [ExitWindowsEx](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-exitwindowsex) |
| A shorter wait for services (`WaitToKillServiceTimeout`) | A service that hasn't finished is stopped in the middle of its work | Microsoft: [Service control handler](https://learn.microsoft.com/en-us/windows/win32/services/service-control-handler-function) |

## No source found

For these we found neither a page of Microsoft's nor a measurement with its method, so they aren't
offered, and we don't claim they do harm: `Win32PrioritySeparation` with special numbers, turning the
DNS cache off, and the hidden "Ultimate Performance" power plan on a home PC.
