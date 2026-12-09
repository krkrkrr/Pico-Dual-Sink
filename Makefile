# Pico-Dual-Sink build entry points. See README for the toolchain.
FW_DIR   := crates/firmware
FW_ELF   := $(FW_DIR)/target/thumbv6m-none-eabi/release/pico-dual-sink
UF2      := dist/pico-dual-sink.uf2
LLBC     := proofs/.build/audio_core.llbc

.PHONY: all uf2 test extract prove size clean

all: test uf2 prove

uf2:
	cd $(FW_DIR) && cargo build --release
	arm-none-eabi-objcopy -O binary $(FW_ELF) dist/pico-dual-sink.bin
	python3 tools/bin2uf2.py dist/pico-dual-sink.bin $(UF2)

size:
	arm-none-eabi-size -A $(FW_ELF) | grep -E '^\.(text|rodata|data|bss|uninit)|Total'

test:
	cargo test

# Rust (audio-core) -> LLBC (Charon) -> Lean (Aeneas). Generated files go to proofs/AudioCore/.
extract:
	mkdir -p proofs/.build
	cd crates/audio-core && charon cargo --preset=aeneas --dest-file ../../$(LLBC)
	aeneas -backend lean -split-files -dest proofs/AudioCore $(LLBC)

prove:
	cd proofs && lake build
	@! grep -rn --include='*.lean' -w sorry proofs/Proofs proofs/AudioCore && echo "no sorry"

clean:
	cargo clean
	cd $(FW_DIR) && cargo clean
	rm -rf dist/*.bin dist/*.uf2 proofs/.build
