class AlertStore {
    items = $state([]);

    send(text, duration = 3000, type = "info") {
        const id = crypto.randomUUID();
        this.items.push({ id, text, type });

        setTimeout(() => {
            this.remove(id);
        }, duration);
    }

    remove(id) {
        this.items = this.items.filter((item) => item.id !== id);
    }
}

export const alertStore = new AlertStore();
export const showAlert = (text, duration, type) => alertStore.send(text, duration, type);