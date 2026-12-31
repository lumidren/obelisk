// What a task can ask the kernel for. Everything else is out of its reach.

// Finished for this slot; continue in the next one.
fn yield() { ecall(0, 0, 0, 0); }

// Put a message in a mailbox. Returns its number, or 0xFFFFFFFF if refused.
fn send(channel: u32, message: &[u32]) -> u32 {
    return ecall(1, channel, addr_of(message), len(message));
}

// Copy the latest message of a mailbox. Returns its number, 0 if there has
// never been one, 0xFFFFFFFF if refused.
fn receive(channel: u32, message: &mut [u32]) -> u32 {
    return ecall(2, channel, addr_of(message), len(message));
}

// Kernel counters: 0 frames, 1 least slack, 2 late slots, 3 faults of task i,
// 4 its last cause, 5 its last pc, 6 its overruns, 7 age of mailbox i in frames.
fn info(what: u32, i: u32) -> u32 { return ecall(3, what, i, 0); }
