
.PHONY: deploy

deploy:
	cargo build
	systemctl --user stop nirid
	sleep 3
	cp ./target/debug/nirid ~/.local/bin/nirid 
	systemctl --user start nirid