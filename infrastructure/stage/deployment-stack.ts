import { Construct } from 'constructs';
import { Stack, StackProps } from 'aws-cdk-lib';

export interface FileManagerV2StackProps extends StackProps {
  stage: string;
}

/**
 * The application stack for the v2 filemanager core. It is empty until the core has resources
 * to deploy.
 */
export class FileManagerV2Stack extends Stack {
  constructor(scope: Construct, id: string, props: FileManagerV2StackProps) {
    super(scope, id, props);
  }
}
