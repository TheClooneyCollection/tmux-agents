# Read caller input before queue locks

An empty recipient variable left a message as the only positional argument to `tmux-ask`. It was treated as a recipient, and the missing body caused an unbounded stdin read while the identity lock was held. An inherited pipe never closed, blocking later sends and spawns.

The user decided that all caller input must be read and validated before identity or queue locks. Both ask and spawn reject positional text with immediately available non-empty stdin, accept empty or idle stdin without waiting, and allow two seconds for a stdin-only body to reach EOF. A timeout rejects the entire body. File input keeps its existing regular-file validation and is read before locking. A lone unknown recipient fails immediately with `missing recipient`.

Identity, blocking queue, note and delivery turn lock acquisition has a five-second bound and reports the lock path. Shared locks may have multiple holders, so errors do not invent an owner PID. Nonblocking delivery locks retain their existing busy result.

Public sends acquire their shared identity lock only after reading their body. A shell-owned file descriptor keeps that lock across the short flock helper and publication, without re-executing the parser or placing large bodies in argv. Internal queue bodies, metadata and session state remain read under their synchronization locks where needed for atomicity; these are application-owned files, not caller-supplied input. Notes consume and validate their finite internal body before their store lock.

Rejected: waiting for EOF with positional text, preserving an unlimited stdin-only wait, putting caller-controlled input inside the critical section, or reporting a stale PID as the owner of a shared lock.
