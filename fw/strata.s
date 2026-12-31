# The part of the kernel that cannot be written in Basalt: saving and
# restoring a task, and touching task memory with the task's own rights.
#
# mscratch holds the context of the running task while a task runs and zero
# while the kernel runs. That is how the entry tells the two apart.

f_trap_vector:
    la   a0, trap_entry
    ret

trap_entry:
    csrrw t6, mscratch, t6
    beqz t6, kernel_trap
    sw   x1, 4(t6)
    sw   x2, 8(t6)
    sw   x3, 12(t6)
    sw   x4, 16(t6)
    sw   x5, 20(t6)
    sw   x6, 24(t6)
    sw   x7, 28(t6)
    sw   x8, 32(t6)
    sw   x9, 36(t6)
    sw   x10, 40(t6)
    sw   x11, 44(t6)
    sw   x12, 48(t6)
    sw   x13, 52(t6)
    sw   x14, 56(t6)
    sw   x15, 60(t6)
    sw   x16, 64(t6)
    sw   x17, 68(t6)
    sw   x18, 72(t6)
    sw   x19, 76(t6)
    sw   x20, 80(t6)
    sw   x21, 84(t6)
    sw   x22, 88(t6)
    sw   x23, 92(t6)
    sw   x24, 96(t6)
    sw   x25, 100(t6)
    sw   x26, 104(t6)
    sw   x27, 108(t6)
    sw   x28, 112(t6)
    sw   x29, 116(t6)
    sw   x30, 120(t6)
    csrr t0, mscratch
    sw   t0, 124(t6)
    csrw mscratch, zero
    csrr t0, mepc
    sw   t0, 0(t6)
    li   sp, KERNEL_STACK
    call f_trap
f_enter:
    lw   t0, 0(a0)
    csrw mepc, t0
    csrw mscratch, a0
    li   t0, 0x80            # MPIE set, previous privilege: user
    csrw mstatus, t0
    mv   t6, a0
    lw   x1, 4(t6)
    lw   x2, 8(t6)
    lw   x3, 12(t6)
    lw   x4, 16(t6)
    lw   x5, 20(t6)
    lw   x6, 24(t6)
    lw   x7, 28(t6)
    lw   x8, 32(t6)
    lw   x9, 36(t6)
    lw   x10, 40(t6)
    lw   x11, 44(t6)
    lw   x12, 48(t6)
    lw   x13, 52(t6)
    lw   x14, 56(t6)
    lw   x15, 60(t6)
    lw   x16, 64(t6)
    lw   x17, 68(t6)
    lw   x18, 72(t6)
    lw   x19, 76(t6)
    lw   x20, 80(t6)
    lw   x21, 84(t6)
    lw   x22, 88(t6)
    lw   x23, 92(t6)
    lw   x24, 96(t6)
    lw   x25, 100(t6)
    lw   x26, 104(t6)
    lw   x27, 108(t6)
    lw   x28, 112(t6)
    lw   x29, 116(t6)
    lw   x30, 120(t6)
    lw   x31, 124(t6)
    mret

# A trap taken in the kernel. The only one that is expected is a copy that hit
# a word the task may not touch: resume at copy_failed. Anything else stops
# the machine in the safe state.
kernel_trap:
    csrr t6, mepc
    la   t5, copy_begin
    bltu t6, t5, kernel_fault
    la   t5, copy_failed
    bgeu t6, t5, kernel_fault
    csrw mepc, t5
    csrw mscratch, zero
    mret
kernel_fault:
    csrr a0, mcause
    andi a0, a0, 0xFF
    li   t0, 0x4000
    or   a0, a0, t0
    li   t0, 0x10000010
    sw   a0, 0(t0)
kernel_stop:
    j    kernel_stop

# meet(time): return a fixed number of cycles after the clock reads `time`.
# A polling loop alone is as coarse as its own length. So poll until at most
# 48 cycles remain, then jump into a run of nops that takes exactly that long.
f_meet:
    li   t1, 0x10000200
    li   t3, 48
meet_poll:
    lw   t0, 0(t1)
    sub  t2, a0, t0
    blt  t3, t2, meet_poll
    ble  t2, zero, meet_end
    la   t4, meet_end
    slli t2, t2, 2
    sub  t4, t4, t2
    jr   t4
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
meet_end:
    ret

# copy_from_task(to, from, words), copy_to_task(to, from, words) -> bool.
# mstatus.MPRV makes the access on the task's side obey the task's PMP view
# and owner tag, because the previous privilege is still user.
copy_begin:
f_copy_from_task:
    li   t0, 0x20000
copy_from_loop:
    beqz a2, copy_done
    csrs mstatus, t0
    lw   t1, 0(a1)
    csrc mstatus, t0
    sw   t1, 0(a0)
    addi a0, a0, 4
    addi a1, a1, 4
    addi a2, a2, -1
    j    copy_from_loop
f_copy_to_task:
    li   t0, 0x20000
copy_to_loop:
    beqz a2, copy_done
    lw   t1, 0(a1)
    csrs mstatus, t0
    sw   t1, 0(a0)
    csrc mstatus, t0
    addi a0, a0, 4
    addi a1, a1, 4
    addi a2, a2, -1
    j    copy_to_loop
copy_done:
    li   a0, 1
    ret
copy_failed:
    li   t0, 0x20000
    csrc mstatus, t0
    li   a0, 0
    ret
