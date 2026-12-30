# GloFy native runtime — own runtime written from scratch in
# x86-64 assembly (Linux syscalls only, no libc). It is emitted
# together with the generated code by the GloFy native backend.
# Value = pointer to a 64-byte cell: [tag][a][b][c][d][e][f][g]
# tags: 0 none 1 bool 2 number(m,scale) 3 string(ptr,len)
# 4 list(array,len,cap) 5 map(pairs,len,cap)
# 6 component(defid,fields-map,name-string)
# 7 store(resource,m,scale,ids) 8 parcel 9 receipt
# 10 table(rows) 11 files(map) 12 network(routes,requests)
# 13 tasks(queue,done) 14 eventlog(entries) 15 resource
# Optimization layer: none/bool singletons, small-integer cache
# (-64..8192, immutable cells shared), integer fast path in
# glo_binop, pointer-equality fast path in glo_equals. Numeric
# functions/loops additionally compile unboxed (see native.rs).
	.intel_syntax noprefix
	.text
	.globl _start
_start:
	# mmap 4 GiB bump heap (virtual; pages commit on touch)
	mov rax, 9
	xor rdi, rdi
	mov rsi, 4294967296
	mov rdx, 3
	mov r10, 0x22
	mov r8, -1
	xor r9, r9
	syscall
	cmp rax, -4096
	ja .Loom
	mov [rip+glo_heap], rax
	mov rcx, 4294967296
	add rax, rcx
	mov [rip+glo_heap_end], rax
	# save argc/argv
	mov rax, [rsp]
	mov [rip+glo_argc], rax
	lea rax, [rsp+8]
	mov [rip+glo_argv], rax
	# caller = "alice"
	lea rdi, [rip+str_alice]
	mov rsi, 5
	call glo_str
	mov [rip+glo_caller_val], rax
	call glo_list_new
	mov [rip+glo_events], rax
	call glo_list_new
	mov [rip+glo_resources], rax
	call glo_main
	call glo_print_events
	mov rax, 60
	xor rdi, rdi
	syscall
.Loom:
	mov rax, 1
	mov rdi, 2
	lea rsi, [rip+msg_oom]
	mov rdx, msg_oom_end-msg_oom
	syscall
	mov rax, 60
	mov rdi, 1
	syscall

# ---------- allocation ----------
	.globl glo_alloc
glo_alloc:	# rdi=size -> rax ptr (16-aligned, zeroed by fresh mmap)
	add rdi, 15
	and rdi, -16
	mov rax, [rip+glo_heap]
	lea rcx, [rax+rdi]
	cmp rcx, [rip+glo_heap_end]
	ja .Loom
	mov [rip+glo_heap], rcx
	ret

	.globl glo_cell
glo_cell:	# rdi=tag -> rax cell
	push rbx
	mov rbx, rdi
	mov rdi, 64
	call glo_alloc
	mov [rax], rbx
	pop rbx
	ret

	.globl glo_none
glo_none:	# singleton: none is immutable, share one cell
	mov rax, [rip+glo_none_cell]
	test rax, rax
	jnz .Lnone_done
	xor rdi, rdi
	call glo_cell
	mov [rip+glo_none_cell], rax
.Lnone_done:
	ret

	.globl glo_bool
glo_bool:	# singletons for true/false (immutable cells)
	and rdi, 1
	lea rcx, [rip+glo_bool_cells]
	mov rax, [rcx+rdi*8]
	test rax, rax
	jnz .Lbool_done
	push rbx
	push rcx
	mov rbx, rdi
	mov rdi, 1
	call glo_cell
	mov [rax+8], rbx
	pop rcx
	mov [rcx+rbx*8], rax
	pop rbx
.Lbool_done:
	ret

# normalize decimal in rdi=m rsi=scale -> rax=m rdx=scale
glo_norm:
	test rdi, rdi
	jnz .Lnorm_loop
	xor rsi, rsi
	mov rax, rdi
	mov rdx, rsi
	ret
.Lnorm_loop:
	test rsi, rsi
	jz .Lnorm_done
	mov rax, rdi
	mov rcx, 10
	cqo
	idiv rcx
	test rdx, rdx
	jnz .Lnorm_done
	mov rdi, rax
	dec rsi
	jmp .Lnorm_loop
.Lnorm_done:
	mov rax, rdi
	mov rdx, rsi
	ret

	.globl glo_num
glo_num:	# rdi=m rsi=scale; small integers are cached/shared
	test rsi, rsi
	jnz .Lnum_general
	cmp rdi, -64
	jl .Lnum_general
	cmp rdi, 8192
	jg .Lnum_general
	lea rcx, [rip+glo_smallints]
	lea rdx, [rdi+64]
	mov rax, [rcx+rdx*8]
	test rax, rax
	jnz .Lnum_cached
	push rbx
	push rdx
	push rcx
	mov rbx, rdi
	mov rdi, 2
	call glo_cell
	mov [rax+8], rbx
	mov qword ptr [rax+16], 0
	pop rcx
	pop rdx
	mov [rcx+rdx*8], rax
	pop rbx
.Lnum_cached:
	ret
.Lnum_general:
	push rbx
	push r12
	call glo_norm
	mov rbx, rax
	mov r12, rdx
	test r12, r12
	jnz .Lnum_alloc
	cmp rbx, -64
	jl .Lnum_alloc
	cmp rbx, 8192
	jg .Lnum_alloc
	# normalized to a small integer: reuse the cache path
	mov rdi, rbx
	xor rsi, rsi
	pop r12
	pop rbx
	jmp glo_num
.Lnum_alloc:
	mov rdi, 2
	call glo_cell
	mov [rax+8], rbx
	mov [rax+16], r12
	pop r12
	pop rbx
	ret

	.globl glo_str
glo_str:	# rdi=ptr rsi=len (no copy)
	push rbx
	push r12
	mov rbx, rdi
	mov r12, rsi
	mov rdi, 3
	call glo_cell
	mov [rax+8], rbx
	mov [rax+16], r12
	pop r12
	pop rbx
	ret

	.globl glo_str_copy
glo_str_copy:	# rdi=ptr rsi=len (copies bytes)
	push rbx
	push r12
	push r13
	mov rbx, rdi
	mov r12, rsi
	lea rdi, [rsi+1]
	call glo_alloc
	mov r13, rax
	xor rcx, rcx
.Lsc_loop:
	cmp rcx, r12
	jae .Lsc_done
	mov dl, [rbx+rcx]
	mov [r13+rcx], dl
	inc rcx
	jmp .Lsc_loop
.Lsc_done:
	mov rdi, r13
	mov rsi, r12
	call glo_str
	pop r13
	pop r12
	pop rbx
	ret

	.globl glo_list_new
glo_list_new:
	push rbx
	mov rdi, 4
	call glo_cell
	mov rbx, rax
	mov rdi, 64
	call glo_alloc
	mov [rbx+8], rax
	mov qword ptr [rbx+16], 0
	mov qword ptr [rbx+24], 8
	mov rax, rbx
	pop rbx
	ret

	.globl glo_map_new
glo_map_new:
	push rbx
	mov rdi, 5
	call glo_cell
	mov rbx, rax
	mov rdi, 128
	call glo_alloc
	mov [rbx+8], rax
	mov qword ptr [rbx+16], 0
	mov qword ptr [rbx+24], 8
	mov rax, rbx
	pop rbx
	ret

# glo_list_push(rdi=list, rsi=value) -> rax list
	.globl glo_list_push
glo_list_push:
	push rbx
	push r12
	mov rbx, rdi
	mov r12, rsi
	mov rax, [rbx+16]
	cmp rax, [rbx+24]
	jb .Llp_room
	# grow x2
	mov rdi, [rbx+24]
	shl rdi, 4
	call glo_alloc
	mov rcx, [rbx+8]
	xor rdx, rdx
.Llp_copy:
	cmp rdx, [rbx+16]
	jae .Llp_copied
	mov r8, [rcx+rdx*8]
	mov [rax+rdx*8], r8
	inc rdx
	jmp .Llp_copy
.Llp_copied:
	mov [rbx+8], rax
	shl qword ptr [rbx+24], 1
.Llp_room:
	mov rax, [rbx+16]
	mov rcx, [rbx+8]
	mov [rcx+rax*8], r12
	inc qword ptr [rbx+16]
	mov rax, rbx
	pop r12
	pop rbx
	ret

# glo_map_put(rdi=map, rsi=key, rdx=value)
	.globl glo_map_put
glo_map_put:
	push rbx
	push r12
	push r13
	push r14
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	xor r14, r14
.Lmp_loop:
	cmp r14, [rbx+16]
	jae .Lmp_new
	mov rax, [rbx+8]
	mov rdi, [rax+r14*8]
	# pairs are 16 bytes: index*2 qwords
	mov rax, r14
	shl rax, 1
	mov rcx, [rbx+8]
	mov rdi, [rcx+rax*8]
	mov rsi, r12
	call glo_equals
	test rax, rax
	jz .Lmp_next
	mov rax, r14
	shl rax, 1
	mov rcx, [rbx+8]
	mov [rcx+rax*8+8], r13
	jmp .Lmp_done
.Lmp_next:
	inc r14
	jmp .Lmp_loop
.Lmp_new:
	mov rax, [rbx+16]
	cmp rax, [rbx+24]
	jb .Lmp_room
	mov rdi, [rbx+24]
	shl rdi, 5
	call glo_alloc
	mov rcx, [rbx+8]
	xor rdx, rdx
	mov r8, [rbx+16]
	shl r8, 1
.Lmp_copy:
	cmp rdx, r8
	jae .Lmp_copied
	mov r9, [rcx+rdx*8]
	mov [rax+rdx*8], r9
	inc rdx
	jmp .Lmp_copy
.Lmp_copied:
	mov [rbx+8], rax
	shl qword ptr [rbx+24], 1
.Lmp_room:
	mov rax, [rbx+16]
	shl rax, 1
	mov rcx, [rbx+8]
	mov [rcx+rax*8], r12
	mov [rcx+rax*8+8], r13
	inc qword ptr [rbx+16]
.Lmp_done:
	mov rax, rbx
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

# glo_map_get(rdi=map, rsi=key) -> rax value or 0
	.globl glo_map_get
glo_map_get:
	push rbx
	push r12
	push r13
	mov rbx, rdi
	mov r12, rsi
	xor r13, r13
.Lmg_loop:
	cmp r13, [rbx+16]
	jae .Lmg_none
	mov rax, r13
	shl rax, 1
	mov rcx, [rbx+8]
	mov rdi, [rcx+rax*8]
	mov rsi, r12
	call glo_equals
	test rax, rax
	jz .Lmg_next
	mov rax, r13
	shl rax, 1
	mov rcx, [rbx+8]
	mov rax, [rcx+rax*8+8]
	jmp .Lmg_done
.Lmg_next:
	inc r13
	jmp .Lmg_loop
.Lmg_none:
	xor rax, rax
.Lmg_done:
	pop r13
	pop r12
	pop rbx
	ret

# ---------- output ----------
	.globl glo_write
glo_write:	# rdi=ptr rsi=len, fd in rdx preserved by caller setup? use glo_write1/2
	push rbx
	push r12
	mov rbx, rdi
	mov r12, rsi
.Lw_loop:
	test r12, r12
	jz .Lw_done
	mov rax, 1
	mov rdi, 1
	mov rsi, rbx
	mov rdx, r12
	syscall
	test rax, rax
	jle .Lw_done
	add rbx, rax
	sub r12, rax
	jmp .Lw_loop
.Lw_done:
	pop r12
	pop rbx
	ret

glo_write_err:	# rdi=ptr rsi=len -> stderr
	push rbx
	push r12
	mov rbx, rdi
	mov r12, rsi
.Lwe_loop:
	test r12, r12
	jz .Lwe_done
	mov rax, 1
	mov rdi, 2
	mov rsi, rbx
	mov rdx, r12
	syscall
	test rax, rax
	jle .Lwe_done
	add rbx, rax
	sub r12, rax
	jmp .Lwe_loop
.Lwe_done:
	pop r12
	pop rbx
	ret

	.globl glo_die
glo_die:	# rdi=ptr rsi=len
	call glo_write_err
	lea rdi, [rip+str_nl]
	mov rsi, 1
	call glo_write_err
	mov rax, 60
	mov rdi, 1
	syscall

	.globl glo_die_val
glo_die_val:	# rdi=prefix ptr rsi=prefix len rdx=value
	push rbx
	mov rbx, rdx
	call glo_write_err
	mov rdi, rbx
	call glo_fmt
	mov rdi, [rax+8]
	mov rsi, [rax+16]
	call glo_write_err
	lea rdi, [rip+str_nl]
	mov rsi, 1
	call glo_write_err
	mov rax, 60
	mov rdi, 1
	syscall

# ---------- formatting into static buffer ----------
# glo_fmt(rdi=value) -> rax string value (copy)
	.globl glo_fmt
glo_fmt:
	push rbx
	lea rax, [rip+glo_fmt_buf]
	mov [rip+glo_fmt_ptr], rax
	call glo_fmt_into
	mov rax, [rip+glo_fmt_ptr]
	lea rcx, [rip+glo_fmt_buf]
	sub rax, rcx
	mov rsi, rax
	lea rdi, [rip+glo_fmt_buf]
	call glo_str_copy
	pop rbx
	ret

glo_fmt_bytes:	# rdi=ptr rsi=len append to fmt buffer
	mov rax, [rip+glo_fmt_ptr]
	lea rcx, [rip+glo_fmt_buf_end]
	lea rdx, [rax+rsi]
	cmp rdx, rcx
	ja .Lfb_done
	xor rcx, rcx
.Lfb_loop:
	cmp rcx, rsi
	jae .Lfb_done2
	mov dl, [rdi+rcx]
	mov [rax+rcx], dl
	inc rcx
	jmp .Lfb_loop
.Lfb_done2:
	add rax, rsi
	mov [rip+glo_fmt_ptr], rax
.Lfb_done:
	ret

glo_fmt_cstr:	# rdi=ptr rsi=len same as bytes
	jmp glo_fmt_bytes

# append signed i64 in rdi
glo_fmt_i64:
	push rbx
	push r12
	sub rsp, 40
	mov rax, rdi
	lea rbx, [rsp+40]
	mov r12, 0
	test rax, rax
	jns .Lfi_pos
	neg rax
	mov r12, 1
.Lfi_pos:
	mov rcx, 10
.Lfi_loop:
	xor rdx, rdx
	div rcx
	add dl, 48
	dec rbx
	mov [rbx], dl
	test rax, rax
	jnz .Lfi_loop
	test r12, r12
	jz .Lfi_out
	dec rbx
	mov byte ptr [rbx], 45
.Lfi_out:
	lea rsi, [rsp+40]
	sub rsi, rbx
	mov rdi, rbx
	call glo_fmt_bytes
	add rsp, 40
	pop r12
	pop rbx
	ret

# append decimal rdi=m rsi=scale
glo_fmt_dec:
	push rbx
	push r12
	push r13
	mov rbx, rdi
	mov r12, rsi
	test r12, r12
	jnz .Lfd_frac
	mov rdi, rbx
	call glo_fmt_i64
	jmp .Lfd_done
.Lfd_frac:
	# sign
	test rbx, rbx
	jns .Lfd_abs
	lea rdi, [rip+str_minus]
	mov rsi, 1
	call glo_fmt_bytes
	neg rbx
.Lfd_abs:
	# pow10(scale) in r13
	mov r13, 1
	mov rcx, r12
.Lfd_pow:
	test rcx, rcx
	jz .Lfd_pow_done
	imul r13, r13, 10
	dec rcx
	jmp .Lfd_pow
.Lfd_pow_done:
	mov rax, rbx
	xor rdx, rdx
	div r13
	mov rbx, rdx
	mov rdi, rax
	call glo_fmt_i64
	lea rdi, [rip+str_dot]
	mov rsi, 1
	call glo_fmt_bytes
	# fractional digits with leading zeros: divisor = pow10(scale-1)
	mov rax, r13
	mov rcx, 10
	xor rdx, rdx
	div rcx
	mov r13, rax
.Lfd_digit:
	test r13, r13
	jz .Lfd_done
	mov rax, rbx
	xor rdx, rdx
	div r13
	mov rbx, rdx
	add al, 48
	push r13
	push rbx
	sub rsp, 16
	mov [rsp], al
	mov rdi, rsp
	mov rsi, 1
	call glo_fmt_bytes
	add rsp, 16
	pop rbx
	pop r13
	mov rax, r13
	mov rcx, 10
	xor rdx, rdx
	div rcx
	mov r13, rax
	jmp .Lfd_digit
.Lfd_done:
	pop r13
	pop r12
	pop rbx
	ret

# glo_fmt_into(rdi=value)
glo_fmt_into:
	push rbx
	push r12
	push r13
	mov rbx, rdi
	mov rax, [rbx]
	cmp rax, 0
	je .Lf_none
	cmp rax, 1
	je .Lf_bool
	cmp rax, 2
	je .Lf_num
	cmp rax, 3
	je .Lf_str
	cmp rax, 4
	je .Lf_list
	cmp rax, 5
	je .Lf_map
	cmp rax, 6
	je .Lf_comp
	cmp rax, 7
	je .Lf_store
	cmp rax, 8
	je .Lf_parcel
	cmp rax, 9
	je .Lf_receipt
	cmp rax, 10
	je .Lf_table
	cmp rax, 11
	je .Lf_files
	cmp rax, 12
	je .Lf_network
	cmp rax, 13
	je .Lf_tasks
	cmp rax, 14
	je .Lf_eventlog
	jmp .Lf_done
.Lf_none:
	lea rdi, [rip+str_none]
	mov rsi, 4
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_bool:
	cmp qword ptr [rbx+8], 0
	je .Lf_false
	lea rdi, [rip+str_true]
	mov rsi, 4
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_false:
	lea rdi, [rip+str_false]
	mov rsi, 5
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_num:
	mov rdi, [rbx+8]
	mov rsi, [rbx+16]
	call glo_fmt_dec
	jmp .Lf_done
.Lf_str:
	mov rdi, [rbx+8]
	mov rsi, [rbx+16]
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_list:
	lea rdi, [rip+str_lbrack]
	mov rsi, 1
	call glo_fmt_bytes
	xor r12, r12
.Lf_list_loop:
	cmp r12, [rbx+16]
	jae .Lf_list_end
	test r12, r12
	jz .Lf_list_item
	lea rdi, [rip+str_comma]
	mov rsi, 2
	call glo_fmt_bytes
.Lf_list_item:
	mov rax, [rbx+8]
	mov rdi, [rax+r12*8]
	call glo_fmt_into
	inc r12
	jmp .Lf_list_loop
.Lf_list_end:
	lea rdi, [rip+str_rbrack]
	mov rsi, 1
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_map:
	lea rdi, [rip+str_lbrace]
	mov rsi, 1
	call glo_fmt_bytes
	xor r12, r12
.Lf_map_loop:
	cmp r12, [rbx+16]
	jae .Lf_map_end
	test r12, r12
	jz .Lf_map_item
	lea rdi, [rip+str_comma]
	mov rsi, 2
	call glo_fmt_bytes
.Lf_map_item:
	mov rax, r12
	shl rax, 1
	mov rcx, [rbx+8]
	mov rdi, [rcx+rax*8]
	call glo_fmt_into
	lea rdi, [rip+str_colon]
	mov rsi, 2
	call glo_fmt_bytes
	mov rax, r12
	shl rax, 1
	mov rcx, [rbx+8]
	mov rdi, [rcx+rax*8+8]
	call glo_fmt_into
	inc r12
	jmp .Lf_map_loop
.Lf_map_end:
	lea rdi, [rip+str_rbrace]
	mov rsi, 1
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_comp:
	lea rdi, [rip+str_component]
	mov rsi, 10
	call glo_fmt_bytes
	mov rax, [rbx+24]
	mov rdi, [rax+8]
	mov rsi, [rax+16]
	call glo_fmt_bytes
	lea rdi, [rip+str_gt]
	mov rsi, 1
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_store:
	lea rdi, [rip+str_store]
	mov rsi, 6
	call glo_fmt_bytes
	jmp .Lf_amount_name
.Lf_parcel:
	lea rdi, [rip+str_parcel]
	mov rsi, 7
	call glo_fmt_bytes
	jmp .Lf_amount_name
.Lf_receipt:
	lea rdi, [rip+str_receipt]
	mov rsi, 8
	call glo_fmt_bytes
.Lf_amount_name:
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_fmt_dec
	lea rdi, [rip+str_space]
	mov rsi, 1
	call glo_fmt_bytes
	mov rax, [rbx+8]
	test rax, rax
	jz .Lf_empty_name
	mov rax, [rax+8]
	mov rdi, [rax+8]
	mov rsi, [rax+16]
	call glo_fmt_bytes
	jmp .Lf_close
.Lf_empty_name:
	lea rdi, [rip+str_empty]
	mov rsi, 5
	call glo_fmt_bytes
.Lf_close:
	lea rdi, [rip+str_rparen]
	mov rsi, 1
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_table:
	lea rdi, [rip+str_table]
	mov rsi, 6
	call glo_fmt_bytes
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	call glo_fmt_i64
	lea rdi, [rip+str_rows]
	mov rsi, 6
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_files:
	lea rdi, [rip+str_files]
	mov rsi, 6
	call glo_fmt_bytes
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	call glo_fmt_i64
	lea rdi, [rip+str_files2]
	mov rsi, 7
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_network:
	lea rdi, [rip+str_network]
	mov rsi, 8
	call glo_fmt_bytes
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	call glo_fmt_i64
	lea rdi, [rip+str_routes]
	mov rsi, 8
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_tasks:
	lea rdi, [rip+str_tasks]
	mov rsi, 6
	call glo_fmt_bytes
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	call glo_fmt_i64
	lea rdi, [rip+str_pending]
	mov rsi, 9
	call glo_fmt_bytes
	jmp .Lf_done
.Lf_eventlog:
	lea rdi, [rip+str_eventlog]
	mov rsi, 9
	call glo_fmt_bytes
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	call glo_fmt_i64
	lea rdi, [rip+str_entries]
	mov rsi, 9
	call glo_fmt_bytes
.Lf_done:
	pop r13
	pop r12
	pop rbx
	ret

	.globl glo_print_value
glo_print_value:
	cmp qword ptr [rdi], 3
	jne .Lpv_fmt
	mov rsi, [rdi+16]
	mov rdi, [rdi+8]
	jmp glo_write
.Lpv_fmt:
	call glo_fmt
	mov rdi, [rax+8]
	mov rsi, [rax+16]
	jmp glo_write

	.globl glo_print_space
glo_print_space:
	lea rdi, [rip+str_space]
	mov rsi, 1
	jmp glo_write

	.globl glo_print_newline
glo_print_newline:
	lea rdi, [rip+str_nl]
	mov rsi, 1
	jmp glo_write

# ---------- truthy / equals ----------
	.globl glo_truthy
glo_truthy:
	mov rax, [rdi]
	cmp rax, 0
	je .Lt_false
	cmp rax, 1
	je .Lt_bool
	cmp rax, 2
	je .Lt_num
	cmp rax, 3
	je .Lt_len16
	cmp rax, 4
	je .Lt_len16
	cmp rax, 5
	je .Lt_len16
	mov rax, 1
	ret
.Lt_bool:
	mov rax, [rdi+8]
	ret
.Lt_num:
	cmp qword ptr [rdi+8], 0
	setne al
	movzx rax, al
	ret
.Lt_len16:
	cmp qword ptr [rdi+16], 0
	setne al
	movzx rax, al
	ret
.Lt_false:
	xor rax, rax
	ret

	.globl glo_equals
glo_equals:	# rdi,rsi -> rax 0/1
	cmp rdi, rsi
	je .Leq_same
	push rbx
	push r12
	push r13
	push r14
	mov rbx, rdi
	mov r12, rsi
	mov rax, [rbx]
	cmp rax, [r12]
	jne .Leq_false
	cmp rax, 0
	je .Leq_true
	cmp rax, 1
	je .Leq_a
	cmp rax, 2
	je .Leq_num
	cmp rax, 3
	je .Leq_str
	cmp rax, 4
	je .Leq_list
	cmp rax, 5
	je .Leq_map
	jmp .Leq_false
.Leq_a:
	mov rax, [rbx+8]
	cmp rax, [r12+8]
	sete al
	movzx rax, al
	jmp .Leq_done
.Leq_num:
	mov rax, [rbx+8]
	cmp rax, [r12+8]
	jne .Leq_false
	mov rax, [rbx+16]
	cmp rax, [r12+16]
	sete al
	movzx rax, al
	jmp .Leq_done
.Leq_str:
	mov rax, [rbx+16]
	cmp rax, [r12+16]
	jne .Leq_false
	xor rcx, rcx
.Leq_str_loop:
	cmp rcx, [rbx+16]
	jae .Leq_true
	mov rax, [rbx+8]
	mov dl, [rax+rcx]
	mov rax, [r12+8]
	cmp dl, [rax+rcx]
	jne .Leq_false
	inc rcx
	jmp .Leq_str_loop
.Leq_list:
	mov rax, [rbx+16]
	cmp rax, [r12+16]
	jne .Leq_false
	xor r13, r13
.Leq_list_loop:
	cmp r13, [rbx+16]
	jae .Leq_true
	mov rax, [rbx+8]
	mov rdi, [rax+r13*8]
	mov rax, [r12+8]
	mov rsi, [rax+r13*8]
	call glo_equals
	test rax, rax
	jz .Leq_false
	inc r13
	jmp .Leq_list_loop
.Leq_map:
	mov rax, [rbx+16]
	cmp rax, [r12+16]
	jne .Leq_false
	xor r13, r13
.Leq_map_loop:
	cmp r13, [rbx+16]
	jae .Leq_true
	mov rax, r13
	shl rax, 1
	mov rcx, [rbx+8]
	mov r14, [rcx+rax*8]
	mov rdi, r12
	mov rsi, r14
	call glo_map_get
	test rax, rax
	jz .Leq_false
	mov rdi, rax
	mov rax, r13
	shl rax, 1
	mov rcx, [rbx+8]
	mov rsi, [rcx+rax*8+8]
	call glo_equals
	test rax, rax
	jz .Leq_false
	inc r13
	jmp .Leq_map_loop
.Leq_same:	# identical cell (cached small int/singleton)
	mov rax, 1
	ret
.Leq_true:
	mov rax, 1
	jmp .Leq_done
.Leq_false:
	xor rax, rax
.Leq_done:
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

# ---------- decimal helpers ----------
# glo_pow10(rdi=n) -> rax (table for n<=18, loop beyond)
	.globl glo_pow10
glo_pow10:
	cmp rdi, 18
	ja .Lp10_loop_init
	lea rcx, [rip+glo_pow10_table]
	mov rax, [rcx+rdi*8]
	ret
.Lp10_loop_init:
	mov rax, 1000000000000000000
	sub rdi, 18
.Lp10_loop:
	test rdi, rdi
	jz .Lp10_done
	imul rax, rax, 10
	dec rdi
	jmp .Lp10_loop
.Lp10_done:
	ret

# align numbers rbx=left r12=right -> rax=lm rdx=rm rcx=scale
glo_align:
	mov rcx, [rbx+16]
	cmp rcx, [r12+16]
	jae .Lal_scale
	mov rcx, [r12+16]
.Lal_scale:
	push rcx
	mov rdi, rcx
	sub rdi, [rbx+16]
	call glo_pow10
	imul rax, [rbx+8]
	push rax
	mov rdi, [rsp+8]
	sub rdi, [r12+16]
	call glo_pow10
	imul rax, [r12+8]
	mov rdx, rax
	pop rax
	pop rcx
	ret

# glo_binop(rdi=op, rsi=left, rdx=right)
# ops: 1+ 2- 3* 4/ 5% 6< 7> 8<= 9>= 10== 11!=
	.globl glo_binop
glo_binop:
	push rbx
	push r12
	push r13
	push r14
	mov r13, rdi
	mov rbx, rsi
	mov r12, rdx
	cmp r13, 10
	je .Lb_eq
	cmp r13, 11
	je .Lb_ne
	cmp r13, 1
	jne .Lb_not_add
	cmp qword ptr [rbx], 3
	je .Lb_concat
	cmp qword ptr [r12], 3
	je .Lb_concat
.Lb_not_add:
	cmp qword ptr [rbx], 3
	jne .Lb_numbers
	cmp qword ptr [r12], 3
	jne .Lb_numbers
	# string compare for < > <= >=
	xor rcx, rcx
.Lb_str_loop:
	cmp rcx, [rbx+16]
	jae .Lb_str_len
	cmp rcx, [r12+16]
	jae .Lb_str_greater
	mov rax, [rbx+8]
	movzx rax, byte ptr [rax+rcx]
	mov rdx, [r12+8]
	movzx rdx, byte ptr [rdx+rcx]
	cmp rax, rdx
	jb .Lb_str_less
	ja .Lb_str_greater
	inc rcx
	jmp .Lb_str_loop
.Lb_str_len:
	mov rax, [rbx+16]
	cmp rax, [r12+16]
	jb .Lb_str_less
	ja .Lb_str_greater
	xor r14, r14
	jmp .Lb_cmp_result
.Lb_str_less:
	mov r14, -1
	jmp .Lb_cmp_result
.Lb_str_greater:
	mov r14, 1
.Lb_cmp_result:
	call glo_cmp_bool
	jmp .Lb_done
.Lb_eq:
	mov rdi, rbx
	mov rsi, r12
	call glo_equals
	mov rdi, rax
	call glo_bool
	jmp .Lb_done
.Lb_ne:
	mov rdi, rbx
	mov rsi, r12
	call glo_equals
	xor rax, 1
	mov rdi, rax
	call glo_bool
	jmp .Lb_done
.Lb_concat:
	mov rdi, rbx
	call glo_fmt
	mov rbx, rax
	mov rdi, r12
	call glo_fmt
	mov r12, rax
	mov rdi, [rbx+16]
	add rdi, [r12+16]
	inc rdi
	call glo_alloc
	mov r14, rax
	xor rcx, rcx
.Lb_cat1:
	cmp rcx, [rbx+16]
	jae .Lb_cat2_init
	mov rdx, [rbx+8]
	mov dl, [rdx+rcx]
	mov [r14+rcx], dl
	inc rcx
	jmp .Lb_cat1
.Lb_cat2_init:
	xor rdx, rdx
.Lb_cat2:
	cmp rdx, [r12+16]
	jae .Lb_cat_done
	mov r8, [r12+8]
	mov r8b, [r8+rdx]
	mov [r14+rcx], r8b
	inc rcx
	inc rdx
	jmp .Lb_cat2
.Lb_cat_done:
	mov rdi, r14
	mov rsi, rcx
	call glo_str
	jmp .Lb_done
.Lb_numbers:
	cmp qword ptr [rbx], 2
	jne .Lb_type_err
	cmp qword ptr [r12], 2
	jne .Lb_type_err
	# integer fast path: both scale 0 -> no align/pow10 calls
	cmp qword ptr [rbx+16], 0
	jne .Lb_decimal
	cmp qword ptr [r12+16], 0
	jne .Lb_decimal
	cmp r13, 4
	je .Lb_decimal
	mov rax, [rbx+8]
	mov rdx, [r12+8]
	cmp r13, 1
	je .Lb_iadd
	cmp r13, 2
	je .Lb_isub
	cmp r13, 3
	je .Lb_imul
	cmp r13, 5
	je .Lb_irem
	cmp rax, rdx
	jl .Lb_less
	jg .Lb_greater
	xor r14, r14
	jmp .Lb_cmp_result2
.Lb_iadd:
	add rax, rdx
	jmp .Lb_imake
.Lb_isub:
	sub rax, rdx
	jmp .Lb_imake
.Lb_imul:
	imul rax, rdx
	jmp .Lb_imake
.Lb_irem:
	test rdx, rdx
	jz .Lb_divzero
	mov rcx, rdx
	cqo
	idiv rcx
	mov rax, rdx
.Lb_imake:
	mov rdi, rax
	xor rsi, rsi
	call glo_num
	jmp .Lb_done
.Lb_decimal:
	cmp r13, 4
	je .Lb_div
	cmp r13, 5
	je .Lb_rem
	cmp r13, 3
	je .Lb_mul
	call glo_align
	# rax=lm rdx=rm rcx=scale
	cmp r13, 1
	je .Lb_add
	cmp r13, 2
	je .Lb_sub
	# comparisons
	cmp rax, rdx
	jl .Lb_less
	jg .Lb_greater
	xor r14, r14
	jmp .Lb_cmp_result2
.Lb_less:
	mov r14, -1
	jmp .Lb_cmp_result2
.Lb_greater:
	mov r14, 1
.Lb_cmp_result2:
	call glo_cmp_bool
	jmp .Lb_done
.Lb_add:
	add rax, rdx
	mov rdi, rax
	mov rsi, rcx
	call glo_num
	jmp .Lb_done
.Lb_sub:
	sub rax, rdx
	mov rdi, rax
	mov rsi, rcx
	call glo_num
	jmp .Lb_done
.Lb_mul:
	mov rax, [rbx+8]
	imul rax, [r12+8]
	mov rdi, rax
	mov rsi, [rbx+16]
	add rsi, [r12+16]
	call glo_num
	jmp .Lb_done
.Lb_div:
	cmp qword ptr [r12+8], 0
	je .Lb_divzero
	# num = lm * 10^(rs+12); den = rm * 10^(ls); scale 12
	mov rdi, [r12+16]
	add rdi, 12
	call glo_pow10
	imul rax, [rbx+8]
	mov r14, rax
	mov rdi, [rbx+16]
	call glo_pow10
	imul rax, [r12+8]
	mov rcx, rax
	mov rax, r14
	cqo
	idiv rcx
	mov rdi, rax
	mov rsi, 12
	call glo_num
	jmp .Lb_done
.Lb_rem:
	cmp qword ptr [r12+8], 0
	je .Lb_divzero
	call glo_align
	mov r14, rcx
	mov rcx, rdx
	cqo
	idiv rcx
	mov rdi, rdx
	mov rsi, r14
	call glo_num
	jmp .Lb_done
.Lb_divzero:
	lea rdi, [rip+msg_divzero]
	mov rsi, msg_divzero_end-msg_divzero
	call glo_die
.Lb_type_err:
	lea rdi, [rip+msg_opnum]
	mov rsi, msg_opnum_end-msg_opnum
	call glo_die
.Lb_done:
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

# ---------- unboxed numeric helpers (optimization layer) ----------
# Values travel as (rax=mantissa, rdx=scale); no cell allocation.
# glo_opt_align: rax=lm rdx=ls rcx=rs r8=rm -> rax=lm' r8=rm' rdx=scale
	.globl glo_opt_align
glo_opt_align:
	cmp rdx, rcx
	je .Loa_done
	jg .Loa_right
	# ls < rs: lm *= 10^(rs-ls), scale = rs
	push r8
	push rcx
	mov rdi, rcx
	sub rdi, rdx
	push rax
	call glo_pow10
	mov rcx, rax
	pop rax
	imul rax, rcx
	pop rdx
	pop r8
	ret
.Loa_right:
	# rs < ls: rm *= 10^(ls-rs), scale = ls
	push rax
	push rdx
	mov rdi, rdx
	sub rdi, rcx
	call glo_pow10
	imul r8, rax
	pop rdx
	pop rax
.Loa_done:
	ret

# glo_opt_norm: rax=m rdx=scale -> normalized (trailing zeros cut)
	.globl glo_opt_norm
glo_opt_norm:
	test rdx, rdx
	jz .Lon_done
	test rax, rax
	jnz .Lon_loop
	xor rdx, rdx
	ret
.Lon_loop:
	test rdx, rdx
	jz .Lon_done
	push rax
	push rdx
	cqo
	mov rcx, 10
	idiv rcx
	test rdx, rdx
	pop rdx
	pop rax
	jnz .Lon_done
	push rdx
	cqo
	mov rcx, 10
	idiv rcx
	pop rdx
	dec rdx
	jmp .Lon_loop
.Lon_done:
	ret

# glo_opt_div: rax=lm rdx=ls rcx=rs r8=rm -> rax=m rdx=12 (boxed semantics)
	.globl glo_opt_div
glo_opt_div:
	test r8, r8
	jz .Lod_zero
	push r8
	push rdx
	lea rdi, [rcx+12]
	push rax
	call glo_pow10
	mov rcx, rax
	pop rax
	imul rax, rcx
	pop rdi
	push rax
	call glo_pow10
	pop rcx
	pop r8
	imul rax, r8
	mov r8, rax
	mov rax, rcx
	cqo
	idiv r8
	mov rdx, 12
	jmp glo_opt_norm
.Lod_zero:
	lea rdi, [rip+msg_divzero]
	mov rsi, msg_divzero_end-msg_divzero
	call glo_die

# glo_opt_rem: rax=lm rdx=ls rcx=rs r8=rm -> rax=m rdx=scale
	.globl glo_opt_rem
glo_opt_rem:
	test r8, r8
	jz .Lod_zero
	call glo_opt_align
	mov r9, rdx
	mov rcx, r8
	cqo
	idiv rcx
	mov rax, rdx
	mov rdx, r9
	jmp glo_opt_norm

# glo_opt_to_i64: rax=m rdx=scale -> rax truncated integer
	.globl glo_opt_to_i64
glo_opt_to_i64:
	test rdx, rdx
	jz .Loti_done
	push rax
	mov rdi, rdx
	call glo_pow10
	mov rcx, rax
	pop rax
	cqo
	idiv rcx
.Loti_done:
	ret

# r13=op r14=cmp(-1/0/1) -> rax bool value
glo_cmp_bool:
	xor rax, rax
	cmp r13, 6
	je .Lcb_lt
	cmp r13, 7
	je .Lcb_gt
	cmp r13, 8
	je .Lcb_le
	cmp r13, 9
	je .Lcb_ge
	jmp .Lcb_make
.Lcb_lt:
	cmp r14, -1
	sete al
	jmp .Lcb_make
.Lcb_gt:
	cmp r14, 1
	sete al
	jmp .Lcb_make
.Lcb_le:
	cmp r14, 1
	setne al
	jmp .Lcb_make
.Lcb_ge:
	cmp r14, -1
	setne al
.Lcb_make:
	movzx rdi, al
	jmp glo_bool

	.globl glo_unary
glo_unary:	# rdi=op(1=!,2=-) rsi=value
	cmp rdi, 1
	je .Lu_not
	cmp qword ptr [rsi], 2
	jne .Lu_err
	mov rdi, [rsi+8]
	neg rdi
	mov rsi, [rsi+16]
	jmp glo_num
.Lu_not:
	mov rdi, rsi
	call glo_truthy
	xor rax, 1
	mov rdi, rax
	jmp glo_bool
.Lu_err:
	lea rdi, [rip+msg_unary]
	mov rsi, msg_unary_end-msg_unary
	call glo_die

# ---------- indexing / iteration ----------

# ---------- UTF-8 helpers (text is characters, not bytes) ----------
# glo_utf8_seqlen(rdi=lead byte) -> rax sequence length 1..4
glo_utf8_seqlen:
	mov rax, rdi
	cmp al, 0xC0
	jb .Lu8_one
	cmp al, 0xE0
	jb .Lu8_two
	cmp al, 0xF0
	jb .Lu8_three
	cmp al, 0xF8
	jb .Lu8_four
.Lu8_one:
	mov rax, 1
	ret
.Lu8_two:
	mov rax, 2
	ret
.Lu8_three:
	mov rax, 3
	ret
.Lu8_four:
	mov rax, 4
	ret

# glo_utf8_count(rdi=ptr, rsi=len) -> rax character count
glo_utf8_count:
	xor rax, rax
	xor rcx, rcx
.Lu8c_loop:
	cmp rcx, rsi
	jae .Lu8c_done
	movzx rdx, byte ptr [rdi+rcx]
	cmp dl, 0x80
	jb .Lu8c_adv1
	cmp dl, 0xC0
	jb .Lu8c_adv1
	cmp dl, 0xE0
	jb .Lu8c_adv2
	cmp dl, 0xF0
	jb .Lu8c_adv3
	add rcx, 4
	jmp .Lu8c_inc
.Lu8c_adv3:
	add rcx, 3
	jmp .Lu8c_inc
.Lu8c_adv2:
	add rcx, 2
	jmp .Lu8c_inc
.Lu8c_adv1:
	inc rcx
.Lu8c_inc:
	inc rax
	jmp .Lu8c_loop
.Lu8c_done:
	ret

# glo_utf8_offset(rdi=ptr, rsi=len, rdx=char index) -> rax byte
# offset, or -1 when the index is outside the text. Index equal
# to the character count returns len (end position).
glo_utf8_offset:
	xor rax, rax
	xor rcx, rcx
.Lu8o_loop:
	cmp rcx, rdx
	je .Lu8o_found
	cmp rax, rsi
	jae .Lu8o_oob
	push rdi
	push rsi
	push rdx
	push rcx
	push rax
	movzx rdi, byte ptr [rdi+rax]
	call glo_utf8_seqlen
	mov r8, rax
	pop rax
	pop rcx
	pop rdx
	pop rsi
	pop rdi
	add rax, r8
	inc rcx
	jmp .Lu8o_loop
.Lu8o_found:
	cmp rax, rsi
	ja .Lu8o_oob
	ret
.Lu8o_oob:
	mov rax, -1
	ret

	.globl glo_index
glo_index:	# rdi=obj rsi=idx
	push rbx
	push r12
	mov rbx, rdi
	mov r12, rsi
	cmp qword ptr [rbx], 4
	je .Li_list
	cmp qword ptr [rbx], 3
	je .Li_str
	cmp qword ptr [rbx], 5
	je .Li_map
	lea rdi, [rip+msg_index]
	mov rsi, msg_index_end-msg_index
	call glo_die
.Li_list:
	mov rax, [r12+8]
	# to_i64: divide by pow10(scale)
	push rax
	mov rdi, [r12+16]
	call glo_pow10
	mov rcx, rax
	pop rax
	cqo
	idiv rcx
	cmp rax, 0
	jl .Li_oob
	cmp rax, [rbx+16]
	jae .Li_oob
	mov rcx, [rbx+8]
	mov rax, [rcx+rax*8]
	jmp .Li_done
.Li_str:
	mov rax, [r12+8]
	push rax
	mov rdi, [r12+16]
	call glo_pow10
	mov rcx, rax
	pop rax
	cqo
	idiv rcx
	cmp rax, 0
	jl .Li_oob
	mov rdi, [rbx+8]
	mov rsi, [rbx+16]
	mov rdx, rax
	call glo_utf8_offset
	cmp rax, 0
	jl .Li_oob
	cmp rax, [rbx+16]
	jae .Li_oob
	push rax
	mov rcx, [rbx+8]
	movzx rdi, byte ptr [rcx+rax]
	call glo_utf8_seqlen
	mov rsi, rax
	pop rax
	mov rcx, [rbx+8]
	lea rdi, [rcx+rax]
	# clamp sequence to remaining bytes
	mov rax, [rbx+16]
	sub rax, rdi
	add rax, rcx
	cmp rsi, rax
	jbe .Li_str_copy
	mov rsi, rax
.Li_str_copy:
	call glo_str_copy
	jmp .Li_done
.Li_map:
	mov rdi, rbx
	mov rsi, r12
	call glo_map_get
	test rax, rax
	jz .Li_oob
	jmp .Li_done
.Li_oob:
	lea rdi, [rip+msg_oob]
	mov rsi, msg_oob_end-msg_oob
	mov rdx, r12
	call glo_die_val
.Li_done:
	pop r12
	pop rbx
	ret

	.globl glo_index_set
glo_index_set:	# rdi=obj rsi=idx rdx=value
	push rbx
	push r12
	push r13
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	cmp qword ptr [rbx], 4
	je .Lis_list
	cmp qword ptr [rbx], 5
	je .Lis_map
	lea rdi, [rip+msg_assign]
	mov rsi, msg_assign_end-msg_assign
	call glo_die
.Lis_list:
	mov rax, [r12+8]
	push rax
	mov rdi, [r12+16]
	call glo_pow10
	mov rcx, rax
	pop rax
	cqo
	idiv rcx
	mov rcx, [rbx+8]
	mov [rcx+rax*8], r13
	mov rax, r13
	jmp .Lis_done
.Lis_map:
	mov rdi, rbx
	mov rsi, r12
	mov rdx, r13
	call glo_map_put
	mov rax, r13
.Lis_done:
	pop r13
	pop r12
	pop rbx
	ret

	.globl glo_iter_items
glo_iter_items:	# rdi=value -> rax list copy
	push rbx
	push r12
	push r13
	mov rbx, rdi
	cmp qword ptr [rbx], 4
	je .Lit_list
	cmp qword ptr [rbx], 3
	je .Lit_str
	cmp qword ptr [rbx], 5
	je .Lit_map
	lea rdi, [rip+msg_for]
	mov rsi, msg_for_end-msg_for
	call glo_die
.Lit_list:
	call glo_list_new
	mov r12, rax
	xor r13, r13
.Lit_list_loop:
	cmp r13, [rbx+16]
	jae .Lit_done
	mov rax, [rbx+8]
	mov rsi, [rax+r13*8]
	mov rdi, r12
	call glo_list_push
	inc r13
	jmp .Lit_list_loop
.Lit_str:
	call glo_list_new
	mov r12, rax
	xor r13, r13
.Lit_str_loop:
	cmp r13, [rbx+16]
	jae .Lit_done
	mov rax, [rbx+8]
	movzx rdi, byte ptr [rax+r13]
	call glo_utf8_seqlen
	mov rsi, rax
	mov rax, [rbx+16]
	sub rax, r13
	cmp rsi, rax
	jbe .Lit_str_len
	mov rsi, rax
.Lit_str_len:
	push rsi
	mov rax, [rbx+8]
	lea rdi, [rax+r13]
	call glo_str_copy
	mov rsi, rax
	mov rdi, r12
	call glo_list_push
	pop rax
	add r13, rax
	jmp .Lit_str_loop
.Lit_map:
	call glo_list_new
	mov r12, rax
	xor r13, r13
.Lit_map_loop:
	cmp r13, [rbx+16]
	jae .Lit_done
	mov rax, r13
	shl rax, 1
	mov rcx, [rbx+8]
	mov rsi, [rcx+rax*8]
	mov rdi, r12
	call glo_list_push
	inc r13
	jmp .Lit_map_loop
.Lit_done:
	mov rax, r12
	pop r13
	pop r12
	pop rbx
	ret

	.globl glo_list_len_val
glo_list_len_val:	# rdi=list -> rax raw len
	mov rax, [rdi+16]
	ret

	.globl glo_list_get_raw
glo_list_get_raw:	# rdi=list rsi=index -> rax value
	mov rax, [rdi+8]
	mov rax, [rax+rsi*8]
	ret

# ---------- caller / require / events ----------
	.globl glo_caller
glo_caller:
	mov rax, [rip+glo_caller_val]
	ret

	.globl glo_set_caller
glo_set_caller:	# rdi=value
	push rbx
	call glo_fmt
	mov [rip+glo_caller_val], rax
	call glo_none
	pop rbx
	ret

	.globl glo_require
glo_require:	# rdi=cond value rsi=msg value or 0
	push rbx
	mov rbx, rsi
	call glo_truthy
	test rax, rax
	jnz .Lreq_ok
	lea rdi, [rip+msg_require]
	mov rsi, msg_require_end-msg_require
	call glo_write_err
	test rbx, rbx
	jz .Lreq_nl
	mov rdi, rbx
	call glo_fmt
	mov rdi, [rax+8]
	mov rsi, [rax+16]
	call glo_write_err
.Lreq_nl:
	lea rdi, [rip+msg_require2]
	mov rsi, msg_require2_end-msg_require2
	call glo_write_err
	mov rax, 60
	mov rdi, 1
	syscall
.Lreq_ok:
	call glo_none
	pop rbx
	ret

	.globl glo_emit
glo_emit:	# rdi=name string value rsi=argc rdx=args ptr
	push rbx
	push r12
	push r13
	push r14
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	call glo_list_new
	mov r14, rax
	mov rdi, r14
	mov rsi, rbx
	call glo_list_push
	xor rcx, rcx
.Lemit_loop:
	cmp rcx, r12
	jae .Lemit_done
	mov rsi, [r13+rcx*8]
	mov rdi, r14
	push rcx
	call glo_list_push
	pop rcx
	inc rcx
	jmp .Lemit_loop
.Lemit_done:
	mov rdi, [rip+glo_events]
	mov rsi, r14
	call glo_list_push
	call glo_none
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

glo_print_events:
	push rbx
	push r12
	push r13
	push r14
	mov rbx, [rip+glo_events]
	xor r12, r12
.Lpe_loop:
	cmp r12, [rbx+16]
	jae .Lpe_done
	mov rax, [rbx+8]
	mov r13, [rax+r12*8]
	lea rdi, [rip+str_event]
	mov rsi, 6
	call glo_write
	mov rax, [r13+8]
	mov rdi, [rax]
	call glo_print_value
	lea rdi, [rip+str_colon]
	mov rsi, 2
	call glo_write
	mov r14, 1
.Lpe_args:
	cmp r14, [r13+16]
	jae .Lpe_nl
	cmp r14, 1
	je .Lpe_arg
	lea rdi, [rip+str_comma]
	mov rsi, 2
	call glo_write
.Lpe_arg:
	mov rax, [r13+8]
	mov rdi, [rax+r14*8]
	call glo_print_value
	inc r14
	jmp .Lpe_args
.Lpe_nl:
	call glo_print_newline
	inc r12
	jmp .Lpe_loop
.Lpe_done:
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

# ---------- component fields ----------
	.globl glo_new_component
glo_new_component:	# rdi=defid rsi=name string value
	push rbx
	push r12
	mov rbx, rdi
	mov r12, rsi
	mov rdi, 6
	call glo_cell
	push rax
	mov [rax+8], rbx
	mov [rax+24], r12
	call glo_map_new
	pop rcx
	mov [rcx+16], rax
	mov rax, rcx
	pop r12
	pop rbx
	ret

	.globl glo_get_field
glo_get_field:	# rdi=component rsi=field name string value
	push rbx
	mov rbx, rsi
	mov rdi, [rdi+16]
	mov rsi, rbx
	call glo_map_get
	test rax, rax
	jnz .Lgf_done
	lea rdi, [rip+msg_field]
	mov rsi, msg_field_end-msg_field
	mov rdx, rbx
	call glo_die_val
.Lgf_done:
	pop rbx
	ret

	.globl glo_set_field
glo_set_field:	# rdi=component rsi=name rdx=value
	push r13
	mov r13, rdx
	mov rdi, [rdi+16]
	call glo_map_put
	mov rax, r13
	pop r13
	ret

# glo_check_access(rdi=self, rsi=field name value, rdx=method name value)
	.globl glo_check_access
glo_check_access:
	push rbx
	push r12
	mov rbx, rdx
	call glo_get_field
	mov r12, rax
	mov rdi, rax
	call glo_fmt
	mov rdi, rax
	mov rsi, [rip+glo_caller_val]
	call glo_equals
	test rax, rax
	jnz .Lca_ok
	lea rdi, [rip+msg_access]
	mov rsi, msg_access_end-msg_access
	call glo_write_err
	mov rdi, rbx
	call glo_print_value_err
	lea rdi, [rip+msg_access2]
	mov rsi, msg_access2_end-msg_access2
	call glo_write_err
	mov rdi, [rip+glo_caller_val]
	call glo_print_value_err
	lea rdi, [rip+str_nl]
	mov rsi, 1
	call glo_write_err
	mov rax, 60
	mov rdi, 1
	syscall
.Lca_ok:
	pop r12
	pop rbx
	ret

glo_print_value_err:
	push rbx
	call glo_fmt
	mov rdi, [rax+8]
	mov rsi, [rax+16]
	call glo_write_err
	pop rbx
	ret

# glo_check_limit(rdi=amount value, rsi=limit m, rdx=limit scale)
	.globl glo_check_limit
glo_check_limit:
	push rbx
	push r12
	push r13
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	cmp qword ptr [rbx], 2
	jne .Lcl_ok
	# compare amount > limit via binop gt with temp number
	mov rdi, r12
	mov rsi, r13
	call glo_num
	mov rdx, rax
	mov rdi, 7
	mov rsi, rbx
	call glo_binop
	mov rdi, rax
	call glo_truthy
	test rax, rax
	jz .Lcl_ok
	lea rdi, [rip+msg_limit]
	mov rsi, msg_limit_end-msg_limit
	mov rdx, rbx
	call glo_die_val
.Lcl_ok:
	pop r13
	pop r12
	pop rbx
	ret

# glo_check_share(rdi=self, rsi=amount, rdx=percent m, rcx=percent scale)
	.globl glo_check_share
glo_check_share:
	push rbx
	push r12
	push r13
	push r14
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	mov r14, rcx
	lea rdi, [rip+str_total]
	mov rsi, 5
	call glo_str
	mov rsi, rax
	mov rdi, rbx
	mov rdi, [rdi+16]
	call glo_map_get
	test rax, rax
	jz .Lcs_ok
	cmp qword ptr [rax], 2
	jne .Lcs_ok
	mov rbx, rax
	mov rdi, r13
	mov rsi, r14
	call glo_num
	mov rdx, rax
	mov rdi, 3
	mov rsi, rbx
	call glo_binop
	mov rbx, rax
	mov rdi, 100
	xor rsi, rsi
	call glo_num
	mov rdx, rax
	mov rdi, 4
	mov rsi, rbx
	call glo_binop
	# rax=cap; check amount > cap
	mov rdx, rax
	mov rdi, 7
	mov rsi, r12
	call glo_binop
	mov rdi, rax
	call glo_truthy
	test rax, rax
	jz .Lcs_ok
	lea rdi, [rip+msg_limit]
	mov rsi, msg_limit_end-msg_limit
	mov rdx, r12
	call glo_die_val
.Lcs_ok:
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

# ---------- resources / store / parcel ----------
# glo_resource(rdi=name val, rsi=amount val, rdx=has_max, rcx=max m, r8=max scale) -> parcel
	.globl glo_resource
glo_resource:
	push rbx
	push r12
	push r13
	push r14
	push r15
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	mov r14, rcx
	mov r15, r8
	# find existing quantity resource with same name
	mov rax, [rip+glo_resources]
	xor rcx, rcx
.Lres_loop:
	cmp rcx, [rax+16]
	jae .Lres_new
	mov rdx, [rax+8]
	mov rdx, [rdx+rcx*8]
	cmp qword ptr [rdx+32], 0
	jne .Lres_next
	push rcx
	push rdx
	mov rdi, [rdx+8]
	call glo_fmt
	mov rdi, rax
	push rax
	mov rdi, rbx
	call glo_fmt
	mov rsi, rax
	pop rdi
	call glo_equals
	pop rdx
	pop rcx
	test rax, rax
	jnz .Lres_found
.Lres_next:
	inc rcx
	mov rax, [rip+glo_resources]
	jmp .Lres_loop
.Lres_found:
	# rdx=resource; total += amount (check max)
	push rdx
	mov rdi, [rdx+16]
	mov rsi, [rdx+24]
	call glo_num
	mov rbx, rax
	mov rdi, 1
	mov rsi, rbx
	mov rdx, r12
	call glo_binop
	mov rbx, rax
	pop rdx
	# max check: resource max or passed max
	cmp qword ptr [rdx+56], 0
	jne .Lres_check_own
	test r13, r13
	jz .Lres_apply
	mov rdi, rbx
	mov rsi, r14
	mov rdx, r15
	push rdx
	call glo_check_total
	pop rdx
	jmp .Lres_apply2
.Lres_check_own:
	mov rdi, rbx
	mov rsi, [rdx+40]
	push rdx
	mov rdx, [rdx+48]
	call glo_check_total
	pop rdx
.Lres_apply:
	# store max if passed and none
	test r13, r13
	jz .Lres_apply2
	cmp qword ptr [rdx+56], 0
	jne .Lres_apply2
	mov [rdx+40], r14
	mov [rdx+48], r15
	mov qword ptr [rdx+56], 1
.Lres_apply2:
	mov rax, [rbx+8]
	mov [rdx+16], rax
	mov rax, [rbx+16]
	mov [rdx+24], rax
	mov rbx, rdx
	jmp .Lres_parcel
.Lres_new:
	# check amount <= max if has
	test r13, r13
	jz .Lres_make
	mov rdi, r12
	mov rsi, r14
	mov rdx, r15
	call glo_check_total
.Lres_make:
	mov rdi, 15
	call glo_cell
	push rax
	mov rdi, rbx
	call glo_fmt
	pop rdx
	mov [rdx+8], rax
	mov rax, [r12+8]
	mov [rdx+16], rax
	mov rax, [r12+16]
	mov [rdx+24], rax
	mov qword ptr [rdx+32], 0
	mov [rdx+40], r14
	mov [rdx+48], r15
	mov [rdx+56], r13
	push rdx
	mov rdi, [rip+glo_resources]
	mov rsi, rdx
	call glo_list_push
	pop rbx
.Lres_parcel:
	mov rdi, 8
	call glo_cell
	mov [rax+8], rbx
	mov rcx, [r12+8]
	mov [rax+16], rcx
	mov rcx, [r12+16]
	mov [rax+24], rcx
	push rax
	call glo_list_new
	pop rcx
	mov [rcx+32], rax
	mov rax, rcx
	pop r15
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

glo_check_total:	# rdi=total val rsi=max m rdx=max scale; die if total>max
	push rbx
	mov rbx, rdi
	call glo_check_limit
	pop rbx
	ret

# glo_unique_items(rdi=name, rsi=count val, rdx=single id flag)
	.globl glo_unique_items
glo_unique_items:
	push rbx
	push r12
	push r13
	push r14
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	mov rdi, 15
	call glo_cell
	mov r14, rax
	mov rdi, rbx
	call glo_fmt
	mov [r14+8], rax
	mov qword ptr [r14+32], 1
	push r14
	mov rdi, [rip+glo_resources]
	mov rsi, r14
	call glo_list_push
	pop r14
	call glo_list_new
	mov rbx, rax
	test r13, r13
	jnz .Lui_single
	# ids 1..count
	mov rax, [r12+8]
	push rax
	mov rdi, [r12+16]
	call glo_pow10
	mov rcx, rax
	pop rax
	cqo
	idiv rcx
	mov r13, rax
	mov [r14+16], rax
	mov qword ptr [r14+24], 0
	mov rcx, 1
.Lui_loop:
	cmp rcx, r13
	jg .Lui_parcel
	push rcx
	mov rdi, rcx
	xor rsi, rsi
	call glo_num
	mov rsi, rax
	mov rdi, rbx
	call glo_list_push
	pop rcx
	inc rcx
	jmp .Lui_loop
.Lui_single:
	mov qword ptr [r14+16], 1
	mov qword ptr [r14+24], 0
	mov rdi, [r12+8]
	mov rsi, [r12+16]
	call glo_num
	mov rsi, rax
	mov rdi, rbx
	call glo_list_push
	mov r13, 1
.Lui_parcel:
	mov rdi, 8
	call glo_cell
	mov [rax+8], r14
	mov [rax+16], r13
	mov qword ptr [rax+24], 0
	mov [rax+32], rbx
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

	.globl glo_store_from
glo_store_from:	# rdi=parcel -> store, parcel emptied
	push rbx
	mov rbx, rdi
	mov rdi, 7
	call glo_cell
	mov rcx, [rbx+8]
	mov [rax+8], rcx
	mov rcx, [rbx+16]
	mov [rax+16], rcx
	mov rcx, [rbx+24]
	mov [rax+24], rcx
	mov rcx, [rbx+32]
	mov [rax+32], rcx
	mov qword ptr [rbx+16], 0
	mov qword ptr [rbx+24], 0
	push rax
	call glo_list_new
	mov [rbx+32], rax
	pop rax
	pop rbx
	ret

	.globl glo_store_empty
glo_store_empty:
	push rbx
	mov rdi, 7
	call glo_cell
	mov rbx, rax
	call glo_list_new
	mov [rbx+32], rax
	mov rax, rbx
	pop rbx
	ret

# ---------- misc builtins ----------
	.globl glo_range
glo_range:	# rdi=argc rsi=args ptr
	push rbx
	push r12
	push r13
	cmp rdi, 1
	je .Lrange_one
	mov rax, [rsi]
	mov rbx, [rax+8]
	mov rax, [rsi+8]
	mov r12, [rax+8]
	jmp .Lrange_make
.Lrange_one:
	xor rbx, rbx
	mov rax, [rsi]
	mov r12, [rax+8]
.Lrange_make:
	call glo_list_new
	mov r13, rax
.Lrange_loop:
	cmp rbx, r12
	jge .Lrange_done
	mov rdi, rbx
	xor rsi, rsi
	call glo_num
	mov rsi, rax
	mov rdi, r13
	call glo_list_push
	inc rbx
	jmp .Lrange_loop
.Lrange_done:
	mov rax, r13
	pop r13
	pop r12
	pop rbx
	ret

	.globl glo_len
glo_len:	# rdi=value -> number
	mov rax, [rdi]
	cmp rax, 3
	je .Llen_str
	cmp rax, 4
	je .Llen16
	cmp rax, 5
	je .Llen16
	lea rdi, [rip+msg_len]
	mov rsi, msg_len_end-msg_len
	call glo_die
.Llen16:
	mov rdi, [rdi+16]
	xor rsi, rsi
	jmp glo_num
.Llen_str:
	mov rsi, [rdi+16]
	mov rdi, [rdi+8]
	call glo_utf8_count
	mov rdi, rax
	xor rsi, rsi
	jmp glo_num

	.globl glo_text
glo_text:
	jmp glo_fmt

	.globl glo_number
glo_number:	# rdi=value -> parse fmt as decimal
	push rbx
	push r12
	push r13
	push r14
	call glo_fmt
	mov rbx, [rax+8]
	mov r12, [rax+16]
	xor rcx, rcx
	xor r13, r13
	xor r14, r14
	xor r8, r8
	cmp rcx, r12
	jae .Lnum_done
	cmp byte ptr [rbx+rcx], 45
	jne .Lnum_loop
	mov r14, 1
	inc rcx
.Lnum_loop:
	cmp rcx, r12
	jae .Lnum_done
	movzx rax, byte ptr [rbx+rcx]
	cmp al, 46
	je .Lnum_dot
	cmp al, 48
	jb .Lnum_err
	cmp al, 57
	ja .Lnum_err
	sub rax, 48
	imul r13, r13, 10
	add r13, rax
	test r8, r8
	jz .Lnum_next
	# scale in stack? use r9
	inc r9
.Lnum_next:
	inc rcx
	jmp .Lnum_loop
.Lnum_dot:
	mov r8, 1
	xor r9, r9
	inc rcx
	jmp .Lnum_loop
.Lnum_done:
	test r14, r14
	jz .Lnum_pos
	neg r13
.Lnum_pos:
	mov rdi, r13
	mov rsi, r9
	test r8, r8
	jnz .Lnum_call
	xor rsi, rsi
.Lnum_call:
	call glo_num
	pop r14
	pop r13
	pop r12
	pop rbx
	ret
.Lnum_err:
	lea rdi, [rip+msg_number]
	mov rsi, msg_number_end-msg_number
	call glo_die

	.globl glo_kind_of
glo_kind_of:
	mov rax, [rdi]
	lea rcx, [rip+kind_ptrs]
	mov rdi, [rcx+rax*8]
	# lengths table
	lea rcx, [rip+kind_lens]
	mov rsi, [rcx+rax*8]
	jmp glo_str

# read whole file: rdi=path ptr rsi=path len -> rax string value or 0
glo_read_file:
	push rbx
	push r12
	push r13
	push r14
	# copy path to stack buffer null-terminated
	sub rsp, 1024
	mov rcx, rsi
	cmp rcx, 1000
	jbe .Lrf_len
	mov rcx, 1000
.Lrf_len:
	xor rdx, rdx
.Lrf_copy:
	cmp rdx, rcx
	jae .Lrf_null
	mov al, [rdi+rdx]
	mov [rsp+rdx], al
	inc rdx
	jmp .Lrf_copy
.Lrf_null:
	mov byte ptr [rsp+rdx], 0
	mov rax, 2
	mov rdi, rsp
	xor rsi, rsi
	xor rdx, rdx
	syscall
	test rax, rax
	js .Lrf_fail
	mov rbx, rax
	mov rdi, 16777216
	call glo_alloc
	mov r12, rax
	xor r13, r13
.Lrf_read:
	mov rax, 0
	mov rdi, rbx
	lea rsi, [r12+r13]
	mov rdx, 1048576
	syscall
	test rax, rax
	jle .Lrf_close
	add r13, rax
	jmp .Lrf_read
.Lrf_close:
	mov rax, 3
	mov rdi, rbx
	syscall
	mov rdi, r12
	mov rsi, r13
	call glo_str
	jmp .Lrf_done
.Lrf_fail:
	xor rax, rax
.Lrf_done:
	add rsp, 1024
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

	.globl glo_input_text
glo_input_text:
	cmp qword ptr [rip+glo_argc], 2
	jb .Lit_empty
	mov rax, [rip+glo_argv]
	mov rdi, [rax+8]
	# strlen
	xor rsi, rsi
.Lit_len:
	cmp byte ptr [rdi+rsi], 0
	je .Lit_read
	inc rsi
	jmp .Lit_len
.Lit_read:
	call glo_read_file
	test rax, rax
	jnz .Lit_ret
.Lit_empty:
	lea rdi, [rip+str_empty2]
	xor rsi, rsi
	call glo_str
.Lit_ret:
	ret

	.globl glo_input_mode
glo_input_mode:
	cmp qword ptr [rip+glo_argc], 3
	jb .Lim_run
	mov rax, [rip+glo_argv]
	mov rdi, [rax+16]
	xor rsi, rsi
.Lim_len:
	cmp byte ptr [rdi+rsi], 0
	je .Lim_make
	inc rsi
	jmp .Lim_len
.Lim_make:
	jmp glo_str
.Lim_run:
	lea rdi, [rip+str_run]
	mov rsi, 3
	jmp glo_str

	.globl glo_program_text
glo_program_text:
	lea rdi, [rip+glo_program_text_data]
	mov rsi, [rip+glo_program_text_len]
	jmp glo_str

	.globl glo_library_text
glo_library_text:	# rdi=name value
	push rbx
	push r12
	sub rsp, 512
	call glo_fmt
	mov rbx, rax
	# try "std/<name>.glofy", then "../std/...", then "glofy-lang/std/..."
	lea r12, [rip+lib_prefix1]
	call glo_try_lib
	test rax, rax
	jnz .Llib_done
	lea r12, [rip+lib_prefix2]
	call glo_try_lib
	test rax, rax
	jnz .Llib_done
	lea r12, [rip+lib_prefix3]
	call glo_try_lib
	test rax, rax
	jnz .Llib_done
	lea rdi, [rip+msg_library]
	mov rsi, msg_library_end-msg_library
	mov rdx, rbx
	call glo_die_val
.Llib_done:
	add rsp, 512
	pop r12
	pop rbx
	ret

# r12=prefix cstr, rbx=name string value, rsp buffer (512) -> rax string or 0
glo_try_lib:
	push r13
	push r14
	lea r13, [rsp+24]
	xor rcx, rcx
.Ltl_prefix:
	mov al, [r12+rcx]
	test al, al
	jz .Ltl_name_init
	mov [r13+rcx], al
	inc rcx
	jmp .Ltl_prefix
.Ltl_name_init:
	xor rdx, rdx
.Ltl_name:
	cmp rdx, [rbx+16]
	jae .Ltl_suffix_init
	mov rax, [rbx+8]
	mov al, [rax+rdx]
	mov [r13+rcx], al
	inc rcx
	inc rdx
	jmp .Ltl_name
.Ltl_suffix_init:
	lea r14, [rip+lib_suffix]
	xor rdx, rdx
.Ltl_suffix:
	mov al, [r14+rdx]
	test al, al
	jz .Ltl_read
	mov [r13+rcx], al
	inc rcx
	inc rdx
	jmp .Ltl_suffix
.Ltl_read:
	mov rdi, r13
	mov rsi, rcx
	call glo_read_file
	pop r14
	pop r13
	ret

# ---------- builtin method dispatch ----------
# glo_builtin_method(rdi=recv, rsi=name_id, rdx=argc, rcx=args)
# name ids: push1 pop2 len3 get4 sum5 contains6 remove7 put8 has9
# keys10 upper11 lower12 trim13 starts_with14 char_at15
# substring16 split17 replace18 amount19 name20 take21 take_item22
# item_ids23 increase24 decrease25 receipt26 destroy27 insert28
# count29 all30 count_where31 find32 write33 read34 exists35
# list36 delete37 route38 post39 has_route40 add41 run_next42
# pending43 done_count44 peek45 record46 last47
	.globl glo_builtin_method
glo_builtin_method:
	push rbx
	push r12
	push r13
	push r14
	push r15
	mov rbx, rdi
	mov r12, rsi
	mov r13, rdx
	mov r14, rcx
	mov rax, [rbx]
	cmp rax, 4
	je .Lbm_list
	cmp rax, 5
	je .Lbm_map
	cmp rax, 3
	je .Lbm_str
	cmp rax, 7
	je .Lbm_store
	cmp rax, 8
	je .Lbm_parcel
	cmp rax, 9
	je .Lbm_receipt
	cmp rax, 10
	je .Lbm_table
	cmp rax, 11
	je .Lbm_files
	cmp rax, 12
	je .Lbm_network
	cmp rax, 13
	je .Lbm_tasks
	cmp rax, 14
	je .Lbm_eventlog
	mov rdi, rax
	xor rsi, rsi
	call glo_num
	mov rdx, rax
	lea rdi, [rip+msg_method_tag]
	mov rsi, msg_method_tag_end-msg_method_tag
	call glo_die_val

.Lbm_list:
	cmp r12, 1
	je .Lbl_push
	cmp r12, 2
	je .Lbl_pop
	cmp r12, 3
	je .Lbl_len
	cmp r12, 4
	je .Lbl_get
	cmp r12, 5
	je .Lbl_sum
	cmp r12, 6
	je .Lbl_contains
	cmp r12, 7
	je .Lbl_remove
	jmp .Lbm_unknown
.Lbl_push:
	mov rdi, rbx
	mov rsi, [r14]
	call glo_list_push
	call glo_none
	jmp .Lbm_done
.Lbl_pop:
	cmp qword ptr [rbx+16], 0
	je .Lbl_empty
	dec qword ptr [rbx+16]
	mov rax, [rbx+16]
	mov rcx, [rbx+8]
	mov rax, [rcx+rax*8]
	jmp .Lbm_done
.Lbl_empty:
	lea rdi, [rip+msg_emptylist]
	mov rsi, msg_emptylist_end-msg_emptylist
	call glo_die
.Lbl_len:
	mov rdi, [rbx+16]
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbl_get:
	mov rdi, rbx
	mov rsi, [r14]
	call glo_index
	jmp .Lbm_done
.Lbl_sum:
	xor rdi, rdi
	xor rsi, rsi
	call glo_num
	mov r15, rax
	xor rcx, rcx
.Lbl_sum_loop:
	cmp rcx, [rbx+16]
	jae .Lbl_sum_done
	mov rax, [rbx+8]
	mov rax, [rax+rcx*8]
	cmp qword ptr [rax], 2
	jne .Lbl_sum_next
	push rcx
	mov rdx, rax
	mov rdi, 1
	mov rsi, r15
	call glo_binop
	mov r15, rax
	pop rcx
.Lbl_sum_next:
	inc rcx
	jmp .Lbl_sum_loop
.Lbl_sum_done:
	mov rax, r15
	jmp .Lbm_done
.Lbl_contains:
	xor rcx, rcx
.Lbl_contains_loop:
	cmp rcx, [rbx+16]
	jae .Lbl_false
	mov rax, [rbx+8]
	mov rdi, [rax+rcx*8]
	mov rsi, [r14]
	push rcx
	call glo_equals
	pop rcx
	test rax, rax
	jnz .Lbl_true
	inc rcx
	jmp .Lbl_contains_loop
.Lbl_remove:
	xor rcx, rcx
.Lbl_remove_loop:
	cmp rcx, [rbx+16]
	jae .Lbl_false
	mov rax, [rbx+8]
	mov rdi, [rax+rcx*8]
	mov rsi, [r14]
	push rcx
	call glo_equals
	pop rcx
	test rax, rax
	jnz .Lbl_remove_found
	inc rcx
	jmp .Lbl_remove_loop
.Lbl_remove_found:
	# shift left from rcx
	mov rax, [rbx+8]
.Lbl_shift:
	lea rdx, [rcx+1]
	cmp rdx, [rbx+16]
	jae .Lbl_shift_done
	mov r8, [rax+rdx*8]
	mov [rax+rcx*8], r8
	inc rcx
	jmp .Lbl_shift
.Lbl_shift_done:
	dec qword ptr [rbx+16]
.Lbl_true:
	mov rdi, 1
	call glo_bool
	jmp .Lbm_done
.Lbl_false:
	xor rdi, rdi
	call glo_bool
	jmp .Lbm_done

.Lbm_map:
	cmp r12, 8
	je .Lbmap_put
	cmp r12, 4
	je .Lbmap_get
	cmp r12, 9
	je .Lbmap_has
	cmp r12, 3
	je .Lbmap_len
	cmp r12, 10
	je .Lbmap_keys
	jmp .Lbm_unknown
.Lbmap_put:
	mov rdi, rbx
	mov rsi, [r14]
	mov rdx, [r14+8]
	call glo_map_put
	call glo_none
	jmp .Lbm_done
.Lbmap_get:
	mov rdi, rbx
	mov rsi, [r14]
	call glo_map_get
	test rax, rax
	jnz .Lbm_done
	xor rdi, rdi
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbmap_has:
	mov rdi, rbx
	mov rsi, [r14]
	call glo_map_get
	test rax, rax
	setne al
	movzx rdi, al
	call glo_bool
	jmp .Lbm_done
.Lbmap_len:
	mov rdi, [rbx+16]
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbmap_keys:
	call glo_list_new
	mov r15, rax
	xor rcx, rcx
.Lbmap_keys_loop:
	cmp rcx, [rbx+16]
	jae .Lbmap_keys_done
	mov rax, rcx
	shl rax, 1
	mov rdx, [rbx+8]
	mov rsi, [rdx+rax*8]
	mov rdi, r15
	push rcx
	call glo_list_push
	pop rcx
	inc rcx
	jmp .Lbmap_keys_loop
.Lbmap_keys_done:
	mov rax, r15
	jmp .Lbm_done

.Lbm_str:
	cmp r12, 3
	je .Lbs_len
	cmp r12, 11
	je .Lbs_upper
	cmp r12, 12
	je .Lbs_lower
	cmp r12, 13
	je .Lbs_trim
	cmp r12, 6
	je .Lbs_contains
	cmp r12, 14
	je .Lbs_starts
	cmp r12, 15
	je .Lbs_charat
	cmp r12, 16
	je .Lbs_substring
	cmp r12, 17
	je .Lbs_split
	cmp r12, 18
	je .Lbs_replace
	jmp .Lbm_unknown
.Lbs_len:
	mov rdi, [rbx+8]
	mov rsi, [rbx+16]
	call glo_utf8_count
	mov rdi, rax
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbs_upper:
	mov r15, 1
	jmp .Lbs_case
.Lbs_lower:
	xor r15, r15
.Lbs_case:
	mov rdi, [rbx+16]
	inc rdi
	call glo_alloc
	mov rcx, rax
	xor rdx, rdx
.Lbs_case_loop:
	cmp rdx, [rbx+16]
	jae .Lbs_case_done
	mov r8, [rbx+8]
	movzx rax, byte ptr [r8+rdx]
	test r15, r15
	jz .Lbs_to_lower
	cmp al, 97
	jb .Lbs_case_store
	cmp al, 122
	ja .Lbs_case_store
	sub al, 32
	jmp .Lbs_case_store
.Lbs_to_lower:
	cmp al, 65
	jb .Lbs_case_store
	cmp al, 90
	ja .Lbs_case_store
	add al, 32
.Lbs_case_store:
	mov [rcx+rdx], al
	inc rdx
	jmp .Lbs_case_loop
.Lbs_case_done:
	mov rdi, rcx
	mov rsi, [rbx+16]
	call glo_str
	jmp .Lbm_done
.Lbs_trim:
	xor rcx, rcx
	mov rdx, [rbx+16]
.Lbs_trim_l:
	cmp rcx, rdx
	jae .Lbs_trim_make
	mov rax, [rbx+8]
	movzx rax, byte ptr [rax+rcx]
	cmp al, 32
	je .Lbs_trim_l_inc
	cmp al, 9
	je .Lbs_trim_l_inc
	cmp al, 10
	je .Lbs_trim_l_inc
	cmp al, 13
	jne .Lbs_trim_r
.Lbs_trim_l_inc:
	inc rcx
	jmp .Lbs_trim_l
.Lbs_trim_r:
	cmp rdx, rcx
	jbe .Lbs_trim_make
	mov rax, [rbx+8]
	movzx rax, byte ptr [rax+rdx-1]
	cmp al, 32
	je .Lbs_trim_r_dec
	cmp al, 9
	je .Lbs_trim_r_dec
	cmp al, 10
	je .Lbs_trim_r_dec
	cmp al, 13
	jne .Lbs_trim_make
.Lbs_trim_r_dec:
	dec rdx
	jmp .Lbs_trim_r
.Lbs_trim_make:
	mov rax, [rbx+8]
	lea rdi, [rax+rcx]
	mov rsi, rdx
	sub rsi, rcx
	call glo_str_copy
	jmp .Lbm_done
.Lbs_contains:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	# search r15 in rbx
	xor rcx, rcx
.Lbs_contains_loop:
	mov rax, [rbx+16]
	sub rax, [r15+16]
	cmp rcx, rax
	jg .Lbl_false
	xor rdx, rdx
.Lbs_contains_inner:
	cmp rdx, [r15+16]
	jae .Lbl_true
	mov rax, [rbx+8]
	lea rax, [rax+rcx]
	mov al, [rax+rdx]
	mov r8, [r15+8]
	cmp al, [r8+rdx]
	jne .Lbs_contains_next
	inc rdx
	jmp .Lbs_contains_inner
.Lbs_contains_next:
	inc rcx
	jmp .Lbs_contains_loop
.Lbs_starts:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	mov rax, [r15+16]
	cmp rax, [rbx+16]
	ja .Lbl_false
	xor rcx, rcx
.Lbs_starts_loop:
	cmp rcx, [r15+16]
	jae .Lbl_true
	mov rax, [rbx+8]
	mov al, [rax+rcx]
	mov rdx, [r15+8]
	cmp al, [rdx+rcx]
	jne .Lbl_false
	inc rcx
	jmp .Lbs_starts_loop
.Lbs_charat:
	mov rdi, rbx
	mov rsi, [r14]
	call glo_index
	jmp .Lbm_done
.Lbs_substring:
	# start/end are character positions; convert to byte offsets
	mov rax, [r14]
	mov rcx, [rax+8]
	cmp rcx, 0
	jge .Lbs_sub_start
	xor rcx, rcx
.Lbs_sub_start:
	mov rdi, [rbx+8]
	mov rsi, [rbx+16]
	mov rdx, rcx
	call glo_utf8_offset
	cmp rax, 0
	jl .Lbs_sub_empty
	mov r15, rax
	cmp r13, 2
	jb .Lbs_sub_end_len
	mov rax, [r14+8]
	mov rcx, [rax+8]
	cmp rcx, 0
	jge .Lbs_sub_end_conv
	xor rcx, rcx
.Lbs_sub_end_conv:
	mov rdi, [rbx+8]
	mov rsi, [rbx+16]
	mov rdx, rcx
	call glo_utf8_offset
	cmp rax, 0
	jge .Lbs_sub_have_end
	mov rax, [rbx+16]
	jmp .Lbs_sub_have_end
.Lbs_sub_end_len:
	mov rax, [rbx+16]
.Lbs_sub_have_end:
	mov rdx, rax
	cmp r15, rdx
	jae .Lbs_sub_empty
	mov rax, [rbx+8]
	lea rdi, [rax+r15]
	mov rsi, rdx
	sub rsi, r15
	call glo_str_copy
	jmp .Lbm_done
.Lbs_sub_empty:
	lea rdi, [rip+str_empty2]
	xor rsi, rsi
	call glo_str
	jmp .Lbm_done
.Lbs_split:
	cmp r13, 1
	jb .Lbs_split_chars
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	cmp qword ptr [r15+16], 0
	je .Lbs_split_chars
	call glo_list_new
	push rax
	xor rcx, rcx
	xor rdx, rdx
.Lbs_split_loop:
	mov rax, [rbx+16]
	sub rax, [r15+16]
	cmp rcx, rax
	jg .Lbs_split_last
	xor r8, r8
.Lbs_split_inner:
	cmp r8, [r15+16]
	jae .Lbs_split_found
	mov rax, [rbx+8]
	lea rax, [rax+rcx]
	mov al, [rax+r8]
	mov r9, [r15+8]
	cmp al, [r9+r8]
	jne .Lbs_split_next
	inc r8
	jmp .Lbs_split_inner
.Lbs_split_found:
	mov rax, [rbx+8]
	lea rdi, [rax+rdx]
	mov rsi, rcx
	sub rsi, rdx
	push rcx
	push rdx
	call glo_str_copy
	mov rsi, rax
	mov rdi, [rsp+16]
	call glo_list_push
	pop rdx
	pop rcx
	add rcx, [r15+16]
	mov rdx, rcx
	jmp .Lbs_split_loop
.Lbs_split_next:
	inc rcx
	jmp .Lbs_split_loop
.Lbs_split_last:
	mov rax, [rbx+8]
	lea rdi, [rax+rdx]
	mov rsi, [rbx+16]
	sub rsi, rdx
	call glo_str_copy
	mov rsi, rax
	pop rdi
	push rdi
	call glo_list_push
	pop rax
	jmp .Lbm_done
.Lbs_split_chars:
	mov rdi, rbx
	call glo_iter_items
	jmp .Lbm_done
.Lbs_replace:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	mov rdi, [r14+8]
	call glo_fmt
	push rax
	call glo_list_new
	push rax
	# build via concat pieces: use fmt buffer? simple: result string value in stack
	lea rdi, [rip+str_empty2]
	xor rsi, rsi
	call glo_str
	push rax
	xor rcx, rcx
	xor rdx, rdx
.Lbs_rep_loop:
	mov rax, [rbx+16]
	sub rax, [r15+16]
	cmp rcx, rax
	jg .Lbs_rep_last
	xor r8, r8
.Lbs_rep_inner:
	cmp r8, [r15+16]
	jae .Lbs_rep_found
	mov rax, [rbx+8]
	lea rax, [rax+rcx]
	mov al, [rax+r8]
	mov r9, [r15+8]
	cmp al, [r9+r8]
	jne .Lbs_rep_next
	inc r8
	jmp .Lbs_rep_inner
.Lbs_rep_found:
	mov rax, [rbx+8]
	lea rdi, [rax+rdx]
	mov rsi, rcx
	sub rsi, rdx
	push rcx
	push rdx
	call glo_str_copy
	mov rdx, rax
	mov rdi, 1
	mov rsi, [rsp+16]
	call glo_binop
	mov [rsp+16], rax
	mov rdx, [rsp+32]
	mov rdi, 1
	mov rsi, [rsp+16]
	call glo_binop
	mov [rsp+16], rax
	pop rdx
	pop rcx
	add rcx, [r15+16]
	mov rdx, rcx
	jmp .Lbs_rep_loop
.Lbs_rep_next:
	inc rcx
	jmp .Lbs_rep_loop
.Lbs_rep_last:
	mov rax, [rbx+8]
	lea rdi, [rax+rdx]
	mov rsi, [rbx+16]
	sub rsi, rdx
	call glo_str_copy
	mov rdx, rax
	mov rdi, 1
	pop rsi
	push rsi
	call glo_binop
	add rsp, 24
	jmp .Lbm_done

.Lbm_store:
	cmp r12, 19
	je .Lbst_amount
	cmp r12, 20
	je .Lbst_name
	cmp r12, 8
	je .Lbst_put
	cmp r12, 21
	je .Lbst_take
	cmp r12, 22
	je .Lbst_take_item
	cmp r12, 23
	je .Lbst_item_ids
	cmp r12, 24
	je .Lbst_increase
	cmp r12, 25
	je .Lbst_decrease
	cmp r12, 26
	je .Lbst_receipt
	jmp .Lbm_unknown
.Lbst_amount:
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	jmp .Lbm_done
.Lbst_name:
	mov rax, [rbx+8]
	test rax, rax
	jz .Lbst_name_empty
	mov rax, [rax+8]
	jmp .Lbm_done
.Lbst_name_empty:
	lea rdi, [rip+str_empty2]
	xor rsi, rsi
	call glo_str
	jmp .Lbm_done
.Lbst_put:
	mov r15, [r14]
	cmp qword ptr [rbx+8], 0
	jne .Lbst_put_check
	mov rax, [r15+8]
	mov [rbx+8], rax
.Lbst_put_check:
	mov rax, [rbx+8]
	cmp rax, [r15+8]
	jne .Lbst_resource_err
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	push rax
	mov rdi, [r15+16]
	mov rsi, [r15+24]
	call glo_num
	mov rdx, rax
	pop rsi
	mov rdi, 1
	call glo_binop
	mov rcx, [rax+8]
	mov [rbx+16], rcx
	mov rcx, [rax+16]
	mov [rbx+24], rcx
	# move ids
	mov rcx, [r15+32]
	xor rdx, rdx
.Lbst_put_ids:
	cmp rdx, [rcx+16]
	jae .Lbst_put_done
	mov rax, [rcx+8]
	mov rsi, [rax+rdx*8]
	mov rdi, [rbx+32]
	push rcx
	push rdx
	call glo_list_push
	pop rdx
	pop rcx
	inc rdx
	jmp .Lbst_put_ids
.Lbst_put_done:
	mov qword ptr [r15+16], 0
	mov qword ptr [r15+24], 0
	call glo_list_new
	mov [r15+32], rax
	call glo_none
	jmp .Lbm_done
.Lbst_resource_err:
	lea rdi, [rip+msg_resource]
	mov rsi, msg_resource_end-msg_resource
	call glo_die
.Lbst_take:
	mov r15, [r14]
	call glo_positive
	cmp qword ptr [rbx+8], 0
	je .Lbst_insufficient
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rdx, rax
	mov rdi, 7
	mov rsi, r15
	call glo_binop
	mov rdi, rax
	call glo_truthy
	test rax, rax
	jnz .Lbst_insufficient
	# store -= amount
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 2
	call glo_binop
	mov rcx, [rax+8]
	mov [rbx+16], rcx
	mov rcx, [rax+16]
	mov [rbx+24], rcx
	mov rdi, 8
	call glo_cell
	mov rcx, [rbx+8]
	mov [rax+8], rcx
	mov rcx, [r15+8]
	mov [rax+16], rcx
	mov rcx, [r15+16]
	mov [rax+24], rcx
	push rax
	# ids if unique: drain first n
	mov rax, [rbx+8]
	cmp qword ptr [rax+32], 1
	jne .Lbst_take_ids_empty
	call glo_list_new
	push rax
	mov rcx, [r15+8]
	mov rdx, [rbx+32]
	cmp rcx, [rdx+16]
	jbe .Lbst_take_n
	mov rcx, [rdx+16]
.Lbst_take_n:
	xor r8, r8
.Lbst_take_ids_loop:
	cmp r8, rcx
	jae .Lbst_take_ids_shift
	mov rax, [rbx+32]
	mov rax, [rax+8]
	mov rsi, [rax+r8*8]
	mov rdi, [rsp]
	push rcx
	push r8
	call glo_list_push
	pop r8
	pop rcx
	inc r8
	jmp .Lbst_take_ids_loop
.Lbst_take_ids_shift:
	mov rax, [rbx+32]
	mov rdx, [rax+16]
	sub rdx, rcx
	mov [rax+16], rdx
	xor r8, r8
.Lbst_shift_loop:
	cmp r8, rdx
	jae .Lbst_take_ids_done
	mov rax, [rbx+32]
	mov rax, [rax+8]
	lea r9, [r8+rcx]
	mov r9, [rax+r9*8]
	mov [rax+r8*8], r9
	inc r8
	jmp .Lbst_shift_loop
.Lbst_take_ids_done:
	pop rax
	pop rcx
	mov [rcx+32], rax
	mov rax, rcx
	jmp .Lbm_done
.Lbst_take_ids_empty:
	call glo_list_new
	pop rcx
	mov [rcx+32], rax
	mov rax, rcx
	jmp .Lbm_done
.Lbst_insufficient:
	lea rdi, [rip+msg_insufficient]
	mov rsi, msg_insufficient_end-msg_insufficient
	call glo_die
.Lbst_take_item:
	mov rax, [r14]
	mov r15, [rax+8]
	mov rcx, [rbx+32]
	xor rdx, rdx
.Lbst_ti_loop:
	cmp rdx, [rcx+16]
	jae .Lbst_ti_err
	mov rax, [rcx+8]
	mov rax, [rax+rdx*8]
	cmp [rax+8], r15
	je .Lbst_ti_found
	inc rdx
	jmp .Lbst_ti_loop
.Lbst_ti_found:
	# remove index rdx
	mov rax, [rcx+8]
.Lbst_ti_shift:
	lea r8, [rdx+1]
	cmp r8, [rcx+16]
	jae .Lbst_ti_removed
	mov r9, [rax+r8*8]
	mov [rax+rdx*8], r9
	inc rdx
	jmp .Lbst_ti_shift
.Lbst_ti_removed:
	dec qword ptr [rcx+16]
	dec qword ptr [rbx+16]
	mov rdi, 8
	call glo_cell
	mov rcx, [rbx+8]
	mov [rax+8], rcx
	mov qword ptr [rax+16], 1
	mov qword ptr [rax+24], 0
	push rax
	call glo_list_new
	push rax
	mov rdi, r15
	xor rsi, rsi
	call glo_num
	mov rsi, rax
	pop rdi
	push rdi
	call glo_list_push
	pop rax
	pop rcx
	mov [rcx+32], rax
	mov rax, rcx
	jmp .Lbm_done
.Lbst_ti_err:
	lea rdi, [rip+msg_item]
	mov rsi, msg_item_end-msg_item
	call glo_die
.Lbst_item_ids:
	mov rax, [rbx+32]
	jmp .Lbm_done
.Lbst_increase:
	mov r15, [r14]
	call glo_positive
	cmp qword ptr [rbx+8], 0
	je .Lbst_empty_err
	mov rax, [rbx+8]
	cmp qword ptr [rax+56], 0
	je .Lbst_inc_apply
	# total + amount <= max
	mov rdi, [rax+16]
	mov rsi, [rax+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 1
	call glo_binop
	mov rdi, rax
	mov rax, [rbx+8]
	mov rsi, [rax+40]
	mov rdx, [rax+48]
	call glo_check_limit
.Lbst_inc_apply:
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	mov rsi, [rax+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 1
	call glo_binop
	mov rcx, [rbx+8]
	mov rdx, [rax+8]
	mov [rcx+16], rdx
	mov rdx, [rax+16]
	mov [rcx+24], rdx
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 1
	call glo_binop
	mov rcx, [rax+8]
	mov [rbx+16], rcx
	mov rcx, [rax+16]
	mov [rbx+24], rcx
	call glo_none
	jmp .Lbm_done
.Lbst_empty_err:
	lea rdi, [rip+msg_emptystore]
	mov rsi, msg_emptystore_end-msg_emptystore
	call glo_die
.Lbst_decrease:
	mov r15, [r14]
	call glo_positive
	cmp qword ptr [rbx+8], 0
	je .Lbst_insufficient
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rdx, rax
	mov rdi, 7
	mov rsi, r15
	call glo_binop
	mov rdi, rax
	call glo_truthy
	test rax, rax
	jnz .Lbst_insufficient
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 2
	call glo_binop
	mov rcx, [rax+8]
	mov [rbx+16], rcx
	mov rcx, [rax+16]
	mov [rbx+24], rcx
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	mov rsi, [rax+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 2
	call glo_binop
	mov rcx, [rbx+8]
	mov rdx, [rax+8]
	mov [rcx+16], rdx
	mov rdx, [rax+16]
	mov [rcx+24], rdx
	call glo_none
	jmp .Lbm_done
.Lbst_receipt:
	cmp qword ptr [rbx+8], 0
	je .Lbst_empty_err
	mov rdi, 9
	call glo_cell
	mov rcx, [rbx+8]
	mov [rax+8], rcx
	mov rcx, [rbx+16]
	mov [rax+16], rcx
	mov rcx, [rbx+24]
	mov [rax+24], rcx
	mov rcx, [rbx+32]
	mov [rax+32], rcx
	jmp .Lbm_done

.Lbm_parcel:
	cmp r12, 19
	je .Lbst_amount
	cmp r12, 20
	je .Lbst_name
	cmp r12, 23
	je .Lbst_item_ids
	cmp r12, 26
	je .Lbst_receipt
	cmp r12, 21
	je .Lbp_take
	cmp r12, 8
	je .Lbp_put
	cmp r12, 27
	je .Lbp_destroy
	jmp .Lbm_unknown
.Lbp_take:
	mov r15, [r14]
	call glo_positive
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rdx, rax
	mov rdi, 7
	mov rsi, r15
	call glo_binop
	mov rdi, rax
	call glo_truthy
	test rax, rax
	jnz .Lbst_insufficient
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 2
	call glo_binop
	mov rcx, [rax+8]
	mov [rbx+16], rcx
	mov rcx, [rax+16]
	mov [rbx+24], rcx
	mov rdi, 8
	call glo_cell
	mov rcx, [rbx+8]
	mov [rax+8], rcx
	mov rcx, [r15+8]
	mov [rax+16], rcx
	mov rcx, [r15+16]
	mov [rax+24], rcx
	push rax
	call glo_list_new
	pop rcx
	mov [rcx+32], rax
	mov rax, rcx
	jmp .Lbm_done
.Lbp_put:
	mov r15, [r14]
	mov rax, [rbx+8]
	cmp rax, [r15+8]
	jne .Lbst_resource_err
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov rsi, rax
	mov rdi, [r15+16]
	push rsi
	mov rsi, [r15+24]
	call glo_num
	mov rdx, rax
	pop rsi
	mov rdi, 1
	call glo_binop
	mov rcx, [rax+8]
	mov [rbx+16], rcx
	mov rcx, [rax+16]
	mov [rbx+24], rcx
	mov qword ptr [r15+16], 0
	mov qword ptr [r15+24], 0
	call glo_list_new
	mov [r15+32], rax
	call glo_none
	jmp .Lbm_done
.Lbp_destroy:
	mov rdi, [rbx+16]
	mov rsi, [rbx+24]
	call glo_num
	mov r15, rax
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	mov rsi, [rax+24]
	call glo_num
	mov rsi, rax
	mov rdx, r15
	mov rdi, 2
	call glo_binop
	mov rcx, [rbx+8]
	mov rdx, [rax+8]
	mov [rcx+16], rdx
	mov rdx, [rax+16]
	mov [rcx+24], rdx
	mov qword ptr [rbx+16], 0
	mov qword ptr [rbx+24], 0
	call glo_list_new
	mov [rbx+32], rax
	mov rax, r15
	jmp .Lbm_done

.Lbm_receipt:
	cmp r12, 19
	je .Lbst_amount
	cmp r12, 20
	je .Lbst_name
	jmp .Lbm_unknown

.Lbm_table:
	cmp r12, 28
	je .Lbtab_insert
	cmp r12, 29
	je .Lbtab_count
	cmp r12, 30
	je .Lbtab_all
	cmp r12, 4
	je .Lbtab_get
	cmp r12, 5
	je .Lbtab_sum
	cmp r12, 31
	je .Lbtab_count_where
	cmp r12, 32
	je .Lbtab_find
	jmp .Lbm_unknown
.Lbtab_insert:
	# clone row map
	mov r15, [r14]
	call glo_map_new
	push rax
	xor rcx, rcx
.Lbtab_clone_loop:
	cmp rcx, [r15+16]
	jae .Lbtab_clone_done
	mov rax, rcx
	shl rax, 1
	mov rdx, [r15+8]
	mov rsi, [rdx+rax*8]
	mov rdx, [rdx+rax*8+8]
	mov rdi, [rsp]
	push rcx
	call glo_map_put
	pop rcx
	inc rcx
	jmp .Lbtab_clone_loop
.Lbtab_clone_done:
	pop rsi
	mov rdi, [rbx+8]
	call glo_list_push
	call glo_none
	jmp .Lbm_done
.Lbtab_count:
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbtab_all:
	mov rax, [rbx+8]
	jmp .Lbm_done
.Lbtab_get:
	mov rdi, [rbx+8]
	mov rsi, [r14]
	call glo_index
	jmp .Lbm_done
.Lbtab_sum:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	xor rdi, rdi
	xor rsi, rsi
	call glo_num
	push rax
	xor rcx, rcx
.Lbtab_sum_loop:
	mov rax, [rbx+8]
	cmp rcx, [rax+16]
	jae .Lbtab_sum_done
	mov rax, [rax+8]
	mov rdi, [rax+rcx*8]
	mov rsi, r15
	push rcx
	call glo_map_get
	pop rcx
	test rax, rax
	jz .Lbtab_sum_next
	cmp qword ptr [rax], 2
	jne .Lbtab_sum_next
	mov rdx, rax
	mov rdi, 1
	mov rsi, [rsp]
	push rcx
	call glo_binop
	pop rcx
	mov [rsp], rax
.Lbtab_sum_next:
	inc rcx
	jmp .Lbtab_sum_loop
.Lbtab_sum_done:
	pop rax
	jmp .Lbm_done
.Lbtab_count_where:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	xor rcx, rcx
	xor r8, r8
.Lbtab_cw_loop:
	mov rax, [rbx+8]
	cmp rcx, [rax+16]
	jae .Lbtab_cw_done
	mov rax, [rax+8]
	mov rdi, [rax+rcx*8]
	mov rsi, r15
	push rcx
	push r8
	call glo_map_get
	pop r8
	pop rcx
	test rax, rax
	jz .Lbtab_cw_next
	mov rdi, rax
	mov rsi, [r14+8]
	push rcx
	push r8
	call glo_equals
	pop r8
	pop rcx
	test rax, rax
	jz .Lbtab_cw_next
	inc r8
.Lbtab_cw_next:
	inc rcx
	jmp .Lbtab_cw_loop
.Lbtab_cw_done:
	mov rdi, r8
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbtab_find:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	call glo_list_new
	push rax
	xor rcx, rcx
.Lbtab_find_loop:
	mov rax, [rbx+8]
	cmp rcx, [rax+16]
	jae .Lbtab_find_done
	mov rax, [rax+8]
	mov rdi, [rax+rcx*8]
	mov rsi, r15
	push rcx
	call glo_map_get
	pop rcx
	test rax, rax
	jz .Lbtab_find_next
	mov rdi, rax
	mov rsi, [r14+8]
	push rcx
	call glo_equals
	pop rcx
	test rax, rax
	jz .Lbtab_find_next
	mov rax, [rbx+8]
	mov rax, [rax+8]
	mov rsi, [rax+rcx*8]
	mov rdi, [rsp]
	push rcx
	call glo_list_push
	pop rcx
.Lbtab_find_next:
	inc rcx
	jmp .Lbtab_find_loop
.Lbtab_find_done:
	pop rax
	jmp .Lbm_done

.Lbm_files:
	cmp r12, 33
	je .Lbf_write
	cmp r12, 34
	je .Lbf_read
	cmp r12, 35
	je .Lbf_exists
	cmp r12, 36
	je .Lbf_list
	cmp r12, 37
	je .Lbf_delete
	jmp .Lbm_unknown
.Lbf_write:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	mov rdi, [r14+8]
	call glo_fmt
	mov rdx, rax
	mov rdi, [rbx+8]
	mov rsi, r15
	call glo_map_put
	call glo_none
	jmp .Lbm_done
.Lbf_read:
	mov rdi, [r14]
	call glo_fmt
	mov rsi, rax
	mov rdi, [rbx+8]
	call glo_map_get
	test rax, rax
	jz .Lbf_notfound
	jmp .Lbm_done
.Lbf_notfound:
	lea rdi, [rip+msg_file]
	mov rsi, msg_file_end-msg_file
	mov rdx, [r14]
	call glo_die_val
.Lbf_exists:
	mov rdi, [r14]
	call glo_fmt
	mov rsi, rax
	mov rdi, [rbx+8]
	call glo_map_get
	test rax, rax
	setne al
	movzx rdi, al
	call glo_bool
	jmp .Lbm_done
.Lbf_list:
	mov rax, [rbx+8]
	# keys list then sort strings (insertion sort)
	call glo_list_new
	mov r15, rax
	mov rax, [rbx+8]
	xor rcx, rcx
.Lbf_keys_loop:
	cmp rcx, [rax+16]
	jae .Lbf_sort_init
	mov rdx, rcx
	shl rdx, 1
	mov r8, [rax+8]
	mov rsi, [r8+rdx*8]
	mov rdi, r15
	push rcx
	push rax
	call glo_list_push
	pop rax
	pop rcx
	inc rcx
	jmp .Lbf_keys_loop
.Lbf_sort_init:
	mov rcx, 1
.Lbf_sort_outer:
	cmp rcx, [r15+16]
	jae .Lbf_sort_done
	mov rax, [r15+8]
	mov r8, [rax+rcx*8]
	mov rdx, rcx
.Lbf_sort_inner:
	test rdx, rdx
	jz .Lbf_sort_place
	mov rax, [r15+8]
	mov rdi, [rax+rdx*8-8]
	mov rsi, r8
	push rcx
	push rdx
	push r8
	mov rdi, 7
	# binop gt: rsi=left rdx=right; reload
	pop r8
	pop rdx
	pop rcx
	mov rax, [r15+8]
	push rcx
	push rdx
	push r8
	mov rsi, [rax+rdx*8-8]
	mov rdx, r8
	mov rdi, 7
	call glo_binop
	mov rdi, rax
	call glo_truthy
	pop r8
	pop rdx
	pop rcx
	test rax, rax
	jz .Lbf_sort_place
	mov rax, [r15+8]
	mov r9, [rax+rdx*8-8]
	mov [rax+rdx*8], r9
	dec rdx
	jmp .Lbf_sort_inner
.Lbf_sort_place:
	mov rax, [r15+8]
	mov [rax+rdx*8], r8
	inc rcx
	jmp .Lbf_sort_outer
.Lbf_sort_done:
	mov rax, r15
	jmp .Lbm_done
.Lbf_delete:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	mov rax, [rbx+8]
	xor rcx, rcx
.Lbf_del_loop:
	cmp rcx, [rax+16]
	jae .Lbl_false
	mov rdx, rcx
	shl rdx, 1
	mov r8, [rax+8]
	mov rdi, [r8+rdx*8]
	mov rsi, r15
	push rcx
	push rax
	call glo_equals
	pop rax
	pop rcx
	test rax, rax
	jnz .Lbf_del_found
	mov rax, [rbx+8]
	inc rcx
	jmp .Lbf_del_loop
.Lbf_del_found:
	mov rax, [rbx+8]
	mov r8, [rax+8]
.Lbf_del_shift:
	lea rdx, [rcx+1]
	cmp rdx, [rax+16]
	jae .Lbf_del_done
	mov r9, rdx
	shl r9, 1
	mov r10, [r8+r9*8]
	mov r11, rcx
	shl r11, 1
	mov [r8+r11*8], r10
	mov r10, [r8+r9*8+8]
	mov [r8+r11*8+8], r10
	inc rcx
	jmp .Lbf_del_shift
.Lbf_del_done:
	dec qword ptr [rax+16]
	jmp .Lbl_true

.Lbm_network:
	cmp r12, 38
	je .Lbnet_route
	cmp r12, 4
	je .Lbnet_get
	cmp r12, 39
	je .Lbnet_get
	cmp r12, 40
	je .Lbnet_has
	cmp r12, 29
	je .Lbnet_count
	jmp .Lbm_unknown
.Lbnet_route:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	mov rdi, [r14+8]
	call glo_fmt
	mov rdx, rax
	mov rdi, [rbx+8]
	mov rsi, r15
	call glo_map_put
	call glo_none
	jmp .Lbm_done
.Lbnet_get:
	mov rdi, [r14]
	call glo_fmt
	mov r15, rax
	mov rdi, [rbx+16]
	mov rsi, r15
	call glo_list_push
	mov rdi, [rbx+8]
	mov rsi, r15
	call glo_map_get
	test rax, rax
	jz .Lbnet_notfound
	jmp .Lbm_done
.Lbnet_notfound:
	lea rdi, [rip+msg_route]
	mov rsi, msg_route_end-msg_route
	mov rdx, [r14]
	call glo_die_val
.Lbnet_has:
	mov rdi, [r14]
	call glo_fmt
	mov rsi, rax
	mov rdi, [rbx+8]
	call glo_map_get
	test rax, rax
	setne al
	movzx rdi, al
	call glo_bool
	jmp .Lbm_done
.Lbnet_count:
	mov rax, [rbx+16]
	mov rdi, [rax+16]
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done

.Lbm_tasks:
	cmp r12, 41
	je .Lbt_add
	cmp r12, 42
	je .Lbt_run_next
	cmp r12, 43
	je .Lbt_pending
	cmp r12, 44
	je .Lbt_done_count
	cmp r12, 45
	je .Lbt_peek
	jmp .Lbm_unknown
.Lbt_add:
	mov rdi, [r14]
	call glo_fmt
	mov rsi, rax
	mov rdi, [rbx+8]
	call glo_list_push
	call glo_none
	jmp .Lbm_done
.Lbt_run_next:
	mov rax, [rbx+8]
	cmp qword ptr [rax+16], 0
	je .Lbt_empty
	mov rax, [rax+8]
	mov r15, [rax]
	# shift queue
	mov rax, [rbx+8]
	mov rcx, [rax+8]
	xor rdx, rdx
.Lbt_shift:
	lea r8, [rdx+1]
	cmp r8, [rax+16]
	jae .Lbt_shifted
	mov r9, [rcx+r8*8]
	mov [rcx+rdx*8], r9
	inc rdx
	jmp .Lbt_shift
.Lbt_shifted:
	dec qword ptr [rax+16]
	mov rdi, [rbx+16]
	mov rsi, r15
	call glo_list_push
	mov rax, r15
	jmp .Lbm_done
.Lbt_empty:
	lea rdi, [rip+msg_task]
	mov rsi, msg_task_end-msg_task
	call glo_die
.Lbt_pending:
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbt_done_count:
	mov rax, [rbx+16]
	mov rdi, [rax+16]
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbt_peek:
	mov rax, [rbx+8]
	cmp qword ptr [rax+16], 0
	je .Lbst_name_empty
	mov rax, [rax+8]
	mov rax, [rax]
	jmp .Lbm_done

.Lbm_eventlog:
	cmp r12, 46
	je .Lbel_record
	cmp r12, 29
	je .Lbel_count
	cmp r12, 47
	je .Lbel_last
	cmp r12, 30
	je .Lbel_all
	jmp .Lbm_unknown
.Lbel_record:
	mov rdi, [r14]
	call glo_fmt
	mov rsi, rax
	mov rdi, [rbx+8]
	call glo_list_push
	call glo_none
	jmp .Lbm_done
.Lbel_count:
	mov rax, [rbx+8]
	mov rdi, [rax+16]
	xor rsi, rsi
	call glo_num
	jmp .Lbm_done
.Lbel_last:
	mov rax, [rbx+8]
	cmp qword ptr [rax+16], 0
	je .Lbst_name_empty
	mov rcx, [rax+16]
	dec rcx
	mov rax, [rax+8]
	mov rax, [rax+rcx*8]
	jmp .Lbm_done
.Lbel_all:
	mov rax, [rbx+8]
	jmp .Lbm_done

.Lbm_unknown:
	mov rdi, r12
	imul rdi, rdi, 100
	add rdi, [rbx]
	xor rsi, rsi
	call glo_num
	mov rdx, rax
	lea rdi, [rip+msg_method]
	mov rsi, msg_method_end-msg_method
	call glo_die_val
.Lbm_done:
	pop r15
	pop r14
	pop r13
	pop r12
	pop rbx
	ret

glo_positive:	# r15=amount value; die if not positive number
	cmp qword ptr [r15], 2
	jne .Lgpos_err
	cmp qword ptr [r15+8], 0
	jle .Lgpos_err
	ret
.Lgpos_err:
	lea rdi, [rip+msg_positive]
	mov rsi, msg_positive_end-msg_positive
	call glo_die

# ---------- data ----------
	.section .rodata
str_alice: .ascii "alice"
str_nl: .ascii "\n"
str_space: .ascii " "
str_minus: .ascii "-"
str_dot: .ascii "."
str_none: .ascii "None"
str_true: .ascii "true"
str_false: .ascii "false"
str_lbrack: .ascii "["
str_rbrack: .ascii "]"
str_lbrace: .ascii "{"
str_rbrace: .ascii "}"
str_comma: .ascii ", "
str_colon: .ascii ": "
str_component: .ascii "Component<"
str_gt: .ascii ">"
str_store: .ascii "Store("
str_parcel: .ascii "Parcel("
str_receipt: .ascii "Receipt("
str_empty: .ascii "empty"
str_empty2: .ascii ""
str_rparen: .ascii ")"
str_table: .ascii "Table("
str_rows: .ascii " rows)"
str_files: .ascii "Files("
str_files2: .ascii " files)"
str_network: .ascii "Network("
str_routes: .ascii " routes)"
str_tasks: .ascii "Tasks("
str_pending: .ascii " pending)"
str_eventlog: .ascii "EventLog("
str_entries: .ascii " entries)"
str_event: .ascii "event "
str_total: .ascii "total"
str_run: .ascii "run"
lib_prefix1: .asciz "std/"
lib_prefix2: .asciz "../std/"
lib_prefix3: .asciz "glofy-lang/std/"
lib_suffix: .asciz ".glofy"
kind_none: .ascii "none"
kind_bool: .ascii "bool"
kind_number: .ascii "number"
kind_string: .ascii "string"
kind_list: .ascii "list"
kind_map: .ascii "map"
kind_component: .ascii "component"
kind_store: .ascii "store"
kind_parcel: .ascii "parcel"
kind_receipt: .ascii "receipt"
kind_table_str: .ascii "table"
kind_files: .ascii "files"
kind_network: .ascii "network"
kind_tasks: .ascii "tasks"
kind_eventlog: .ascii "eventlog"
	.align 8
kind_ptrs:
	.quad kind_none, kind_bool, kind_number, kind_string, kind_list
	.quad kind_map, kind_component, kind_store, kind_parcel, kind_receipt
	.quad kind_table_str, kind_files, kind_network, kind_tasks, kind_eventlog
kind_lens:
	.quad 4,4,6,6,4,3,9,5,6,7,5,5,7,5,8
	.align 8
glo_pow10_table:
	.quad 1,10,100,1000,10000,100000,1000000,10000000,100000000
	.quad 1000000000,10000000000,100000000000,1000000000000
	.quad 10000000000000,100000000000000,1000000000000000
	.quad 10000000000000000,100000000000000000,1000000000000000000
msg_divzero: .ascii "divisao por zero nao e permitida (matematica segura) | division by zero is not allowed (safe math)"
msg_divzero_end:
msg_opnum: .ascii "operador espera numeros | operator expects numbers"
msg_opnum_end:
msg_unary: .ascii "unary - expects a number"
msg_unary_end:
msg_index: .ascii "value is not indexable"
msg_index_end:
msg_oob: .ascii "indice/chave nao existe: "
msg_oob_end:
msg_assign: .ascii "invalid assignment target"
msg_assign_end:
msg_for: .ascii "for precisa de lista ou texto | for needs a list or text"
msg_for_end:
msg_require: .ascii "condicao nao cumprida: "
msg_require_end:
msg_require2: .ascii " | require failed\n"
msg_require2_end:
msg_field: .ascii "no field "
msg_field_end:
msg_access: .ascii "acesso negado: "
msg_access_end:
msg_access2: .ascii " | access denied, caller is "
msg_access2_end:
msg_limit: .ascii "limite de seguranca excedido: "
msg_limit_end:
msg_len: .ascii "len expects list, map or text"
msg_len_end:
msg_number: .ascii "texto nao e numero | text is not a number"
msg_number_end:
msg_library: .ascii "modulo da biblioteca GloFy nao encontrado: glofy::"
msg_library_end:
msg_oom: .ascii "sem memoria | out of memory\n"
msg_oom_end:
msg_method: .ascii "method not found on value id "
msg_method_end:
msg_method_tag: .ascii "method not found on value tag "
msg_method_tag_end:
msg_emptylist: .ascii "lista vazia | empty list"
msg_emptylist_end:
msg_resource: .ascii "recurso diferente nao entra neste store | different resource does not belong in this store"
msg_resource_end:
msg_insufficient: .ascii "saldo insuficiente | insufficient balance"
msg_insufficient_end:
msg_item: .ascii "item nao esta neste store | item is not in this store"
msg_item_end:
msg_emptystore: .ascii "empty store"
msg_emptystore_end:
msg_file: .ascii "arquivo nao encontrado: "
msg_file_end:
msg_route: .ascii "rota nao encontrada: "
msg_route_end:
msg_task: .ascii "nenhuma tarefa pendente | no pending task"
msg_task_end:
msg_positive: .ascii "amount must be positive"
msg_positive_end:

	.bss
	.align 8
glo_heap: .quad 0
glo_heap_end: .quad 0
glo_argc: .quad 0
glo_argv: .quad 0
glo_caller_val: .quad 0
glo_events: .quad 0
glo_resources: .quad 0
glo_fmt_ptr: .quad 0
glo_none_cell: .quad 0
glo_bool_cells: .skip 16
glo_smallints: .skip 8257*8
glo_fmt_buf: .skip 16777216
glo_fmt_buf_end:
	.section .note.GNU-stack,"",@progbits
