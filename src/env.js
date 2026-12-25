import { defineEnvVars } from '@sveltejs/kit/env';

export const variables = defineEnvVars({
	PUBLIC_APP_HOST: {
		public: true
	},
	PUBLIC_APP_NAME: {
		public: true
	}
});